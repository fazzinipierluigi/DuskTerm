FROM archlinux:latest
RUN pacman -Syu --noconfirm --needed xorg-server-xvfb xdotool imagemagick openbox vim less htop tmux \
    vulkan-swrast vulkan-icd-loader libxkbcommon-x11 libxcb xcb-util-cursor fontconfig ttf-dejavu \
    noto-fonts-cjk noto-fonts-emoji wayland python gcc make curl && \
    mkdir /tmp/v && curl -fsSL https://invisible-island.net/datafiles/release/vttest.tar.gz | tar -xz -C /tmp/v --strip-components=1 && \
    cd /tmp/v && ./configure --prefix=/usr/local >/dev/null && make -j8 >/dev/null && make install >/dev/null && \
    rm -rf /tmp/v && pacman -Scc --noconfirm
# A compositor lets GPUI draw client-side decorations, as on GNOME. xprop reads window state. gnome-keyring is a test keychain.
RUN pacman -S --noconfirm --needed xcompmgr xorg-xprop gnome-keyring dbus lrzsz && pacman -Scc --noconfirm
