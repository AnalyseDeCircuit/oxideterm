# Fernomade remote screen

The [snapshot module](src/snapshot/) maintains the screen used by SSP.
It derives from Jesse Luehrs' [vt100 0.16.2](https://github.com/doy/vt100-rust/tree/eb66ffaf7d771c13303ef73b29f6f2a56fdacecf)
(revision `eb66ffaf7d771c13303ef73b29f6f2a56fdacecf`, copyright 2016 Jesse
Luehrs). The [MIT license](../../../licenses/third-party/VT100-LICENSE-MIT)
is included in native distributions. The surrounding state/history code
remains Apache-2.0.

## P8 modifications

- Preserve the upstream attributes, cell, grid, row, screen and ANSI writer
  from `src/{attrs,cell,grid,row,screen,term}.rs`. Paths are module-relative;
  the mode and SGR handlers iterate Engine Core parameter groups. The screen
  keeps its own wrapping, colors, alternate grid, cursor and mode semantics.
  SSP uses the original screen delta and snapshot encoders, not a desktop
  repaint or a replay of divergent host commands.
- [The event receiver](src/snapshot/mod.rs) adapts the supported control
  subset from `perform.rs`. No upstream parser, callback dispatcher or VTE
  dependency is included. Indexed runs reuse the engine's CRLF offsets.
  Unobserved OSC bodies are discarded without retaining clipboard or title
  data in the scanner.
- [RemoteTerminalState](src/lib.rs) owns one Engine Core byte parser per
  branch. A clone replays shared history, including unfinished input and
  intervening viewport changes. An exact prefix still sends only its suffix.
  A divergent delta requires equal dimensions, no divergent resize and both
  scanners at a complete boundary. Compaction also requires a complete
  boundary. These decisions read the active parser instead of reparsing
  concatenated history. Echo acknowledgements and control ordering remain
  owned by SSP.

For the scanner's split UTF-8 correction and reference corpus, see the
[parser contract](../../terminal/oxideterm-terminal-engine/PARSER_CONTRACT.md).
