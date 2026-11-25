# Cross-compiles DuskTerm for x86_64-pc-windows-gnu from Linux. Build tools only: nothing in
# this image is linked into the product except the mingw-w64 runtime (GCC runtime exception).
# vkd3d-compiler (LGPL, Wine project) compiles GPUI's HLSL shaders to DXBC in place of fxc.exe;
# it runs at build time and is never shipped.
FROM archlinux:latest
RUN pacman -Sy --noconfirm --needed archlinux-keyring \
 && pacman -Su --noconfirm --needed rustup mingw-w64-gcc vkd3d gcc pkgconf zip \
 && pacman -Scc --noconfirm
# Same channel name as rust-toolchain.toml, so rustup does not fetch a second toolchain.
RUN rustup toolchain install 1.100.0 --profile minimal --component rustfmt,clippy \
 && rustup default 1.100.0 \
 && rustup target add --toolchain 1.100.0 x86_64-pc-windows-gnu
ENV CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
    GPUI_SHADER_COMPILER=vkd3d-compiler
WORKDIR /src
