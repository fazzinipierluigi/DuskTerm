# Candidate: x86_64-pc-windows-msvc from Linux with cargo-xwin. Building this image accepts
# nothing. Running `cargo xwin build` downloads Microsoft's CRT and Windows SDK, which requires
# accepting Microsoft's license (XWIN_ACCEPT_LICENSE=1): only the owner may do that.
# Build after the gnu image: docker build -t duskterm-wincross-gnu bench/windows/cross
#   docker build -t duskterm-wincross-xwin -f bench/windows/cross/xwin.Dockerfile bench/windows/cross
FROM duskterm-wincross-gnu
RUN pacman -Sy --noconfirm --needed clang lld llvm \
 && pacman -Scc --noconfirm
RUN rustup target add --toolchain 1.100.0 x86_64-pc-windows-msvc \
 && cargo install --locked cargo-xwin \
 && rm -rf /root/.cargo/registry
ENV GPUI_SHADER_COMPILER=vkd3d-compiler
WORKDIR /src
