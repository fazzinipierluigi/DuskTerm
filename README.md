<p align="center">
  <img src="docs/assets/web/icon-192.png" width="96" height="96" alt="DuskTerm icon: Dusk the raccoon wearing orange goggles and a dark beanie">
</p>

<h1 align="center">DuskTerm</h1>

<p align="center">A modular, memory-efficient desktop terminal emulator in Rust.</p>

<p align="center">
  <img src="docs/assets/web/mascot-720.webp" width="560" alt="Dusk, the DuskTerm mascot: a hacker raccoon in a binary-code hoodie typing among holographic terminal screens">
</p>

**Status:** first release candidate (0.1.0), a preview. See the [changelog](CHANGELOG.md).

Licensed under the [MIT License](LICENSE). See [third-party notices](NOTICE.md).

## Acknowledgments

DuskTerm stands on the work of many open source projects. Thank you to:

- [Tabby](https://github.com/Eugeny/tabby): the functional and visual reference. Its hotkeys, color schemes and Italian translations are reused with attribution.
- [kitty](https://github.com/kovidgoyal/kitty): ideas for GPU rendering and performance (behavior only, no code).
- [iTerm2](https://github.com/gnachman/iTerm2): the idea behind the AI chat (behavior only, no code).
- [Alacritty](https://github.com/alacritty/alacritty): the speed yardstick for output throughput.
- [xterm.js](https://github.com/xtermjs/xterm.js): the reference for resize and reflow behavior.
- [Zed](https://github.com/zed-industries/zed): its GPUI framework draws DuskTerm's interface.
- [WezTerm](https://github.com/wezterm/wezterm): its `portable-pty` crate runs the shells.
- [Windows Terminal](https://github.com/microsoft/terminal): ConPTY and OpenConsole on Windows.
- [tmux](https://github.com/tmux/tmux): control mode, which DuskTerm speaks to show tmux windows as tabs.
- [OpenSSH](https://www.openssh.com/): the reference for SSH behavior and file formats.
- [vte](https://github.com/alacritty/vte): the escape sequence parser under DuskTerm's own grid.
- [russh](https://github.com/Eugeny/russh): the SSH implementation.
- [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) and [Nerd Fonts](https://github.com/ryanoasis/nerd-fonts): the bundled font.
- [Tabler Icons](https://github.com/tabler/tabler-icons): the interface icons.
