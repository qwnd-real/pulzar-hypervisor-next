//! Compiles the Intel cryptography primitives out of the pinned submodule into
//! the one static library this crate links.
//!
//! The library is built the way its own `MERGED_BLD` configuration builds it —
//! every source compiled once per processor generation, each generation's
//! symbols carrying that generation's prefix — except that two generations
//! are built rather than all of them, and nothing is dispatched between them
//! by the library. Which generation runs is the caller's decision, made once
//! from what the processor reports; see [`VARIANTS`].
//!
//! # Why the target is spelled out
//!
//! The code is compiled for `x86_64-unknown-windows-coff` whatever cargo is
//! building for. That is the triple whose objects both consumers link: the
//! hypervisor loads the library as a freestanding image on its own, and the
//! host build links the very same objects into native tests. A compiler
//! targeting the host's MSVC environment would add default-library directives
//! to every object, and a freestanding image has no libraries to find.

use std::{
    env,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

/// The Intel cryptography primitives, relative to the workspace root.
const IPP_SUBMODULE: &str = "third_party/cryptography-primitives";

/// A file that only exists if the submodule has actually been checked out, used
/// to tell an uninitialized submodule from a broken one.
const IPP_WITNESS: &str = "include/ippcp.h";

/// The triple the C is compiled for. See the module documentation.
const CLANG_TARGET: &str = "x86_64-unknown-windows-coff";

/// Where the assembler is looked for on Windows when neither `NASM` nor `PATH`
/// names it.
const NASM_DEFAULT: &str = r"C:\NASM\nasm.exe";

/// One processor generation the library is built for.
struct Variant {
    /// What every symbol of this generation is prefixed with, and what the
    /// library calls the generation.
    prefix: &'static str,
    /// The macro the library's sources and assembly select the generation by.
    define: &'static str,
    /// What the library's own build passes the compiler for the generation.
    ///
    /// These are the library's flags unchanged, so the instruction set the
    /// compiler may use anywhere in this generation's code is exactly the one
    /// the library's dispatcher requires before it would pick the generation.
    flags: &'static [&'static str],
    /// Whether this generation also defines the library's tables and its
    /// processor detection.
    data: bool,
}

/// The generations built, which are the two the hypervisor chooses between.
///
/// The library's merged build defines its tables of constants, and the code
/// that reads the processor's features, once, in its oldest generation, and
/// leaves every other generation to refer to them. That generation is not
/// built here — it would run on processors this TPM does not — so the
/// definitions are made by the older of the two built instead, which is the
/// only difference from the library's own arrangement. Both generations are
/// linked together, so every reference resolves.
const VARIANTS: [Variant; 2] = [
    Variant {
        prefix: "l9",
        define: "_L9",
        flags: &[
            "-march=haswell",
            "-mavx2",
            "-maes",
            "-mvaes",
            "-mpclmul",
            "-mvpclmulqdq",
            "-msha",
            "-mrdrnd",
            "-mrdseed",
        ],
        data: true,
    },
    Variant {
        prefix: "k1",
        define: "_K1",
        flags: &[
            "-march=icelake-server",
            "-maes",
            "-mavx512f",
            "-mavx512cd",
            "-mavx512vl",
            "-mavx512bw",
            "-mavx512dq",
            "-mavx512ifma",
            "-mpclmul",
            "-msha",
            "-mrdrnd",
            "-mrdseed",
            "-madx",
            "-mgfni",
            "-mvaes",
            "-mvpclmulqdq",
            "-mavx512vbmi",
            "-mavx512vbmi2",
        ],
        data: false,
    },
];

/// What both the compiler and the assembler are told, for every generation.
///
/// The first two select the Windows x64 conventions in the library's headers
/// and assembly. The last keeps the library from warning about its own
/// deprecated functions, which it still defines.
const COMMON_DEFINES: [&str; 3] = ["WIN32E", "_ARCH_EM64T", "_NO_IPP_DEPRECATED"];

/// The directories under the library's `sources/ippcp` whose sources are
/// built, besides the ones directly in it.
///
/// What is left out — the other symmetric ciphers, the post-quantum and
/// hash-based signature schemes, the random bit generators — is unreachable
/// from the hashes, AES, big numbers and elliptic curves the TPM computes
/// with, and the link of a consumer would say so if it were not.
const SOURCE_DIRECTORIES: [&str; 2] = ["hash", "gfpec"];

fn main() {
    let root = workspace_root();
    let ipp = root.join(IPP_SUBMODULE);
    assert!(
        ipp.join(IPP_WITNESS).is_file(),
        "{} is empty; run `git submodule update --init --recursive`",
        ipp.display()
    );
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR for a build script"));

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", ipp.join("sources").display());
    println!("cargo:rerun-if-changed={}", ipp.join("include").display());
    println!("cargo:rerun-if-env-changed=NASM");

    let headers = out.join("ipp-headers");
    generate_headers(&ipp, &headers);

    let sources = c_sources(&ipp);
    let assembly = assembly_sources(&ipp);
    let nasm = nasm();

    let mut objects = Vec::new();
    for variant in &VARIANTS {
        let objects_dir = out.join("ipp").join(variant.prefix);
        objects.extend(compile(variant, &ipp, &headers, &sources, &objects_dir));
        objects.extend(assemble(&nasm, variant, &ipp, &assembly, &objects_dir));
    }
    archive(&objects, &out);
}

/// The workspace this crate is a member of.
fn workspace_root() -> PathBuf {
    let manifest =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(Path::parent)
        .expect("the manifest lives two directories below the workspace root")
        .to_path_buf()
}

/// Writes the headers the library's merged build generates, which are what
/// give each generation's symbols their prefix.
///
/// The library produces them by running a script over its public header, to
/// rename every public function; this reads the same declarations the same
/// way, so that the build needs no interpreter. Two kinds are written:
///
/// - `ippcp_cpuspc.h` renames each function to its prefixed form for whichever
///   generation is being compiled, and is what the library's own sources
///   include.
/// - `single_cpu/ippcp_<prefix>.h` renames them all to the one generation
///   named, and is for a caller that wants the functions of that generation
///   only.
fn generate_headers(ipp: &Path, headers: &Path) {
    let public = fs::read_to_string(ipp.join("include/ippcp.h"))
        .expect("the library's public header is readable");
    let names = public_functions(&public);
    assert!(
        !names.is_empty(),
        "no public function found in the library's header"
    );

    let single_cpu = headers.join("single_cpu");
    fs::create_dir_all(&single_cpu).expect("the output directory is writable");

    let renamed = definitions(&names, |name| format!("OWNAPI({name})"));
    fs::write(headers.join("ippcp_cpuspc.h"), renamed).expect("the output directory is writable");

    for variant in &VARIANTS {
        let prefix = variant.prefix;
        let renamed = definitions(&names, |name| format!("{prefix}_{name}"));
        fs::write(single_cpu.join(format!("ippcp_{prefix}.h")), renamed)
            .expect("the output directory is writable");
    }
}

/// A header that defines each name to the text `replacement` makes of it.
fn definitions(names: &[&str], replacement: impl Fn(&str) -> String) -> String {
    let mut header = String::new();
    for name in names {
        writeln!(header, "#define {name} {}", replacement(name))
            .expect("writing to a string cannot fail");
    }
    header
}

/// The name of every function the library's public header declares.
///
/// Each is declared on a line of the form `IPPAPI( <type>, <name>, ( ... ) )`.
fn public_functions(header: &str) -> Vec<&str> {
    header
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("IPPAPI"))
        .filter_map(|declaration| {
            let mut fields = declaration.trim_start().strip_prefix('(')?.split(',');
            let _type = fields.next()?;
            fields.next().map(str::trim)
        })
        .collect()
}

/// Every C source that is built, in a fixed order.
fn c_sources(ipp: &Path) -> Vec<PathBuf> {
    let base = ipp.join("sources/ippcp");
    let mut sources = c_files_in(&base);
    for directory in SOURCE_DIRECTORIES {
        walk(&base.join(directory), &mut sources);
    }
    assert!(!sources.is_empty(), "{} holds no C sources", base.display());
    // `read_dir` yields in whatever order the filesystem does, and the archive
    // member order follows it. Sorting is what makes the same checkout produce
    // the same static library twice.
    sources.sort();
    sources
}

/// Every NASM source, in a fixed order.
fn assembly_sources(ipp: &Path) -> Vec<PathBuf> {
    let directory = ipp.join("sources/ippcp/asm_intel64");
    let mut sources: Vec<_> = read(&directory)
        .into_iter()
        .filter(|path| extension_is(path, "asm"))
        .collect();
    assert!(
        !sources.is_empty(),
        "{} holds no assembly sources",
        directory.display()
    );
    sources.sort();
    sources
}

/// The C files directly in a directory.
fn c_files_in(directory: &Path) -> Vec<PathBuf> {
    read(directory)
        .into_iter()
        .filter(|path| extension_is(path, "c"))
        .collect()
}

/// Appends every C file in a directory and the ones below it.
fn walk(directory: &Path, sources: &mut Vec<PathBuf>) {
    for path in read(directory) {
        if path.is_dir() {
            walk(&path, sources);
        } else if extension_is(&path, "c") {
            sources.push(path);
        }
    }
}

/// The entries of a directory.
fn read(directory: &Path) -> Vec<PathBuf> {
    fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("{} is not readable: {error}", directory.display()))
        .map(|entry| entry.expect("a directory's entries are readable").path())
        .collect()
}

/// Whether a path has the given extension.
fn extension_is(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|found| found == extension)
}

/// Compiles the C sources for one generation and returns the objects.
///
/// The sources are compiled with the library's own definitions and include
/// paths, and, where the library's build has them, its flags. Warnings are off
/// because the library is not this crate's code to fix.
fn compile(
    variant: &Variant,
    ipp: &Path,
    headers: &Path,
    sources: &[PathBuf],
    out: &Path,
) -> Vec<PathBuf> {
    let base = ipp.join("sources/ippcp");
    let mut build = c_build(out);
    build
        .files(sources)
        .include(&base)
        .include(ipp.join("sources/include"))
        .include(ipp.join("include"))
        .include(headers)
        // The multi-buffer headers the library's RSA code includes.
        .include(base.join("crypto_mb/include"))
        .define("_MERGED_BLD", None)
        .define(variant.define, None)
        .warnings(false);
    for define in COMMON_DEFINES {
        build.define(define, None);
    }
    if variant.data {
        build.define("_IPP_DATA", "1");
    }
    build.flags(variant.flags);
    build.compile_intermediates()
}

/// A compiler invocation with what every C source here shares.
fn c_build(out: &Path) -> cc::Build {
    let mut build = cc::Build::new();
    build
        .compiler("clang")
        .archiver("llvm-ar")
        .out_dir(out)
        .cargo_metadata(false)
        .flag(format!("--target={CLANG_TARGET}"))
        .std("c99")
        // The library reaches for nothing outside the headers the compiler
        // provides itself. Saying so keeps a host build from resolving a
        // header out of the host's sysroot that a freestanding one would not.
        .flag("-ffreestanding")
        .flag("-fno-stack-protector")
        .flag("-mno-red-zone")
        .flag("-ffunction-sections")
        .flag("-fdata-sections")
        // The library declares its alignment with `__declspec`.
        .flag("-fdeclspec")
        // The packing the library's own build gives its structures.
        .flag("-fpack-struct=16");
    build
}

/// Assembles the NASM sources for one generation and returns the objects.
fn assemble(
    nasm: &Path,
    variant: &Variant,
    ipp: &Path,
    sources: &[PathBuf],
    out: &Path,
) -> Vec<PathBuf> {
    let include = ipp.join("sources/include");
    let kernels = ipp.join("sources/ippcp/asm_intel64");
    fs::create_dir_all(out).expect("the output directory is writable");

    let assembler = |source: &Path, object: &Path| {
        let mut command = Command::new(nasm);
        command.args(["-f", "win64"]);
        for define in COMMON_DEFINES {
            command.arg(format!("-D{define}"));
        }
        command.arg("-D_MERGED_BLD");
        command.arg(format!("-D{}", variant.define));
        if variant.data {
            command.arg("-D_IPP_DATA=1");
        }
        // Directories are given with a trailing separator because NASM
        // concatenates them with the name an `%include` asks for.
        for directory in [&include, &kernels] {
            command.arg(format!("-I{}/", directory.display()));
        }
        command.arg("-o").arg(object).arg(source);
        command
    };

    let objects: Vec<_> = sources
        .iter()
        .map(|source| {
            out.join(
                source
                    .with_extension("obj")
                    .file_name()
                    .expect("a file name"),
            )
        })
        .collect();
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..parallelism() {
            scope.spawn(|| {
                while let Some(index) = Some(next.fetch_add(1, Ordering::Relaxed))
                    .filter(|&index| index < sources.len())
                {
                    let mut command = assembler(&sources[index], &objects[index]);
                    let status = command
                        .status()
                        .unwrap_or_else(|error| panic!("{} did not run: {error}", nasm.display()));
                    assert!(status.success(), "assembling failed: {command:?}");
                }
            });
        }
    });
    objects
}

/// How many processes to run at once, being what cargo allows its jobs.
fn parallelism() -> usize {
    env::var("NUM_JOBS")
        .ok()
        .and_then(|jobs| jobs.parse().ok())
        .or_else(|| thread::available_parallelism().ok().map(usize::from))
        .unwrap_or(1)
}

/// The assembler: the `NASM` variable, else `nasm` on the path, else where the
/// build documents installing it.
fn nasm() -> PathBuf {
    if let Some(path) = env::var_os("NASM") {
        return PathBuf::from(path);
    }
    let found = env::var_os("PATH").and_then(|path| {
        env::split_paths(&path)
            .map(|directory| directory.join(format!("nasm{}", env::consts::EXE_SUFFIX)))
            .find(|candidate| candidate.is_file())
    });
    if let Some(found) = found {
        return found;
    }
    let default = PathBuf::from(NASM_DEFAULT);
    assert!(
        default.is_file(),
        "NASM is needed to assemble the cryptography kernels: install it at {NASM_DEFAULT}, \
         put it on PATH, or set NASM to the executable"
    );
    default
}

/// Collects every object into the static library the crate links.
fn archive(objects: &[PathBuf], out: &Path) {
    let mut build = c_build(out);
    // The one place the link directives are wanted.
    build.cargo_metadata(true).objects(objects);
    build.compile("tpm_guest");
}
