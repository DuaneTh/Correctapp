$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
$msvcBase = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC\14.44.35207"
$sdkInclude = "C:\Program Files (x86)\Windows Kits\10\Include\10.0.26100.0"
$sdkLib = "C:\Program Files (x86)\Windows Kits\10\Lib\10.0.26100.0"
$env:INCLUDE = "$msvcBase\include;$sdkInclude\ucrt;$sdkInclude\um;$sdkInclude\shared"
$env:LIB = "$msvcBase\lib\x64;$sdkLib\ucrt\x64;$sdkLib\um\x64"
$env:PATH = "$msvcBase\bin\Hostx64\x64;$env:PATH"
cargo test --manifest-path "C:\Users\Duane\Pictures\test\panopticon-app\src-tauri\Cargo.toml" 2>&1
