param(
    [Parameter(Mandatory=$true)][string]$Label,
    [Parameter(Mandatory=$true)][string[]]$Packages
)
$ErrorActionPreference = 'Stop'
$env:PATH = 'C:\Program Files\LLVM\bin;C:\NASM;' + $env:PATH
$env:CC_x86_64_pc_windows_msvc = 'clang-cl'
$env:NASM = 'C:\NASM\nasm.exe'
$fixLogDir = Join-Path $PSScriptRoot ('fix-' + $Label)
New-Item -ItemType Directory -Path $fixLogDir -Force | Out-Null
$fixChecks = @(
    @{ Name='build-default'; Args=@('build','-p','hv-loader','-p','hv-core') },
    @{ Name='build-nested'; Args=@('build','-p','hv-loader','-p','hv-core','--features','hv-core/nested,hv-loader/nested') },
    @{ Name='build-vtpm'; Args=@('build','-p','hv-loader','-p','hv-core','--features','hv-core/vtpm') },
    @{ Name='build-nested-vtpm'; Args=@('build','-p','hv-loader','-p','hv-core','--features','hv-core/nested,hv-loader/nested,hv-core/vtpm') },
    @{ Name='clippy-workspace'; Args=@('clippy','--all-targets') },
    @{ Name='clippy-nested'; Args=@('clippy','-p','hv-loader','-p','hv-core','--features','hv-core/nested,hv-loader/nested') },
    @{ Name='clippy-vtpm'; Args=@('clippy','-p','hv-loader','-p','hv-core','--features','hv-core/vtpm') },
    @{ Name='clippy-nested-vtpm'; Args=@('clippy','-p','hv-loader','-p','hv-core','--features','hv-core/nested,hv-loader/nested,hv-core/vtpm') },
    @{ Name='fmt'; Args=@('fmt','--all','--','--check') }
)
$fixTestArgs = @('test','--release')
foreach ($fixPackage in $Packages) { $fixTestArgs += @('-p',$fixPackage) }
$fixChecks += @{ Name='host-tests'; Args=$fixTestArgs }
foreach ($fixCheck in $fixChecks) {
    Write-Output ('Running ' + $fixCheck.Name)
    $fixArgs = $fixCheck.Args
    $fixLog = Join-Path $fixLogDir ($fixCheck.Name + '.log')
    & cargo @fixArgs *> $fixLog
    $fixExit = $LASTEXITCODE
    if ($fixExit -ne 0) {
        Get-Content -LiteralPath $fixLog -Tail 100
        throw ($fixCheck.Name + ' failed with exit ' + $fixExit)
    }
    if (Select-String -LiteralPath $fixLog -Pattern '^warning(?:\[|:)' -Quiet) {
        Get-Content -LiteralPath $fixLog -Tail 100
        throw ($fixCheck.Name + ' reported a warning')
    }
    Write-Output ('Passed ' + $fixCheck.Name)
}
