
#[cfg(test)]
mod probe {
    extern crate std;
    use super::*;

    // out, in u64 words: 0..8 zmm17 during, 8..10 xmm2 during, 10 k3 during,
    // 11 mxcsr during, 12 fcw during, 13..21 zmm17 after, 21..23 xmm2 after,
    // 23 mxcsr in, 24 k3 after, 25 mxcsr after
    #[target_feature(enable = "avx512f,avx512bw")]
    unsafe fn round_trip(guest: *mut u8, own: *mut u8, mask: u64, out: &mut [u64; 32]) {
        unsafe {
            core::arch::asm!(
                "vpternlogd zmm17, zmm17, zmm17, 0xff",
                "pcmpeqd xmm2, xmm2",
                "kxnorw k3, k3, k3",
                "mov dword ptr [{o} + 184], 0x9f80",
                "ldmxcsr [{o} + 184]",
                "xsavec64 [{g}]",
                "xrstor64 [{w}]",
                "vmovdqu64 [{o}], zmm17",
                "movdqu [{o} + 64], xmm2",
                "kmovw ecx, k3",
                "mov [{o} + 80], rcx",
                "stmxcsr [{o} + 88]",
                "fnstcw [{o} + 96]",
                "vpxord zmm17, zmm17, zmm17",
                "xsavec64 [{w}]",
                "xrstor64 [{g}]",
                "vmovdqu64 [{o} + 104], zmm17",
                "movdqu [{o} + 168], xmm2",
                "kmovw ecx, k3",
                "mov [{o} + 192], rcx",
                "stmxcsr [{o} + 200]",
                "mov dword ptr [{o} + 208], 0x1f80",
                "ldmxcsr [{o} + 208]",
                g = in(reg) guest,
                w = in(reg) own,
                o = in(reg) out.as_mut_ptr(),
                in("eax") mask as u32,
                in("edx") (mask >> 32) as u32,
                out("rcx") _,
                out("zmm17") _, out("xmm2") _, out("k3") _,
            );
        }
    }

    #[test]
    fn hardware_accepts_the_areas() {
        let mut guest = Area::new(Mask::Avx512).unwrap();
        let mut own = Area::new(Mask::Avx512).unwrap();
        std::println!("lines {}", guest.lines.len());
        let mut out = [0u64; 32];
        let mask = Mask::Avx512.components().bits();
        unsafe {
            round_trip(guest.lines.as_mut_ptr().cast(), own.lines.as_mut_ptr().cast(), mask, &mut out);
        }
        std::println!("{out:x?}");
        assert!(out[0..8].iter().all(|&w| w == 0), "zmm17 initial");
        assert_eq!(&out[8..10], &[0, 0], "xmm2 initial");
        assert_eq!(out[10], 0, "k3 initial");
        assert_eq!(out[11] as u32, 0x1f80, "mxcsr initial");
        assert_eq!(out[12] as u16, 0x37f, "fcw initial");
        assert!(out[13..21].iter().all(|&w| w == u64::MAX), "zmm17 back");
        assert_eq!(&out[21..23], &[u64::MAX, u64::MAX], "xmm2 back");
        assert_eq!(out[24] as u16, 0xffff, "k3 back");
        assert_eq!(out[25] as u32, 0x9f80, "mxcsr back");
    }
}
