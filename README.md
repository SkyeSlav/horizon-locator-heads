# Locator Heads

<p align="center"><img src="logo.png" alt="Locator Heads logo: a player head on the locator bar" width="180"></p>

<p align="center">
  <a href="https://github.com/SkyeSlav/locator-heads/releases/latest"><img src="https://img.shields.io/github/v/release/SkyeSlav/locator-heads" alt="Latest release"></a>
  <a href="https://github.com/SkyeSlav/locator-heads/actions/workflows/release.yml"><img src="https://github.com/SkyeSlav/locator-heads/actions/workflows/release.yml/badge.svg" alt="Release build status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/SkyeSlav/locator-heads" alt="License: MIT"></a>
  <a href="https://github.com/SkyeSlav/locator-heads/commits/main"><img src="https://img.shields.io/github/last-commit/SkyeSlav/locator-heads" alt="Last commit"></a>
</p>

<p align="center">
  <a href="https://github.com/SkyeSlav/locator-heads/stargazers"><img src="https://img.shields.io/github/stars/SkyeSlav/locator-heads" alt="Stars"></a>
  <a href="https://github.com/SkyeSlav/locator-heads/releases/latest"><img src="https://img.shields.io/github/downloads/SkyeSlav/locator-heads/total" alt="Downloads"></a>
  <a href="https://github.com/SkyeSlav/locator-heads"><img src="https://img.shields.io/github/languages/top/SkyeSlav/locator-heads" alt="Top language"></a>
  <a href="https://github.com/starling-client/starling"><img src="https://img.shields.io/badge/Starling-Preview%207-1f1e48" alt="Built for Starling Preview 7"></a>
</p>

Player heads on the locator bar for Starling: every other player on the server shows as their head instead of a coloured dot. Based on the idea behind 
[Locator Heads](https://github.com/Haage001/locator-heads) by Haage001.

Built for Starling. The `.smod` is a Sunrise native mod, so it also
runs on Sunrise (Starling's upstream). Originally built for
Horizon/Starling as a mixin mod; the current
build is the `.smod` below — the old `.hnmod` is frozen at 1.0.0, see
[Legacy (.hnmod)](#legacy-hnmod).

> **Releases:** grab the ready-built file from the [latest release](https://github.com/SkyeSlav/locator-heads/releases/latest) — no build needed. 
`locator_heads-1.1.1.smod` is the Sunrise native build (SDK `814d486a`,
game 26.3). It loads on Starling Preview 7.

- **Heads replace the dots** — no dot shows under a head, at any distance. Heads slide along the bar as you turn and shrink with distance the same way vanilla 
does, and work for far away players too, not just ones close by.
- **Heads only when the locator bar shows** — pick up XP and they hide for a few seconds while the XP bar is up, then come back.
- **Compass** — N/E/S/W letters over the bar, or coordinates if you prefer, with a shadow toggle.
- **Borders** — team colour, or a colour you pick with `/lh bordercolor <hex>`.
- **Names** — off, always, looking at, or while the player list is open. Names take the border colour and slide in.
- **Filtering** — include or exclude players by name.
- **Two-color chat** — chat lines carry an amber bold tag and a moon-grey message.

The `.smod` draws the heads with the Sunrise API (no mixins): the vanilla bar stays underneath and the mod paints heads, compass, names and borders on top of it. Heads come from the waypoints the server tracks, so a head shows for a player at any distance — on a server that never sends waypoint packets, no heads ever show. Two small differences from the old mixin build: at 1.0x a thin rim of the vanilla dot can show around a head when borders are off, and a nearby player whose waypoint the server does not track gets no head.

## Install

### Sunrise (`.smod`, 1.1.1)

Targets Starling; also compatible with Sunrise (Starling's upstream).

Download `locator_heads-1.1.1.smod` from the
[latest release](https://github.com/SkyeSlav/locator-heads/releases/latest),
then install it in the Sunrise launcher: Mods > Installed > Add from
source > Local `.smod` file. Or copy it into the instance's
`sunrise-native-mods/` folder and add `mod.locator_heads:true` to
`sunrise-mods.txt` in the same game folder. You can also install
straight from this repo (Add from source > Repository); the launcher
builds it from `smod/`.

Newly installed mods are off by default — enable it on the Mods page.
First install shows a trust notice: a native `.smod` runs unsandboxed
on your machine, so the launcher asks you to confirm it comes from a
source you trust. The install must allow native code.

Build it from this repo if you want (needs Rust 1.99+ and the
`cargo sunrise-mod` tool; the tool fetches the pinned SDK itself):

```sh
cd smod && cargo sunrise-mod build   # target/sunrise-mod/locator_heads-1.1.1.smod
```

## Commands

`/lh` and `/locatorheads` do the same thing.

- `/lh` — status: the settings and the filter lists.
- `/lh toggle` — turn the mod on/off.
- `/lh filter include <names>` — only these players get heads.
- `/lh filter exclude <names>` — these players never get heads.
- `/lh filter clear` — clear both lists.
- `/lh bordercolor <hex>` — the static border colour, e.g. `/lh bordercolor FF0000`.

The settings page (Options > Mods > Locator Heads) has the same settings, grouped into four clusters: Display (heads, head size), Compass (compass and its colour/coordinates/shadow), Border (border and its style/thickness, static border colour) and Names (names, filter mode). The filter lists are free text, so they are set with the commands above.

## How it works

- Heads come from the waypoints the server tracks for players, so a head shows for a player at any distance.
- While the locator bar shows, the vanilla dots are still drawn underneath and the mod paints the heads, compass, names and borders on top.
- Heads draw only when the locator bar is the current bar. On a server that never sends waypoint packets, no heads ever show.

## Legacy (.hnmod)

- **1.0.0 `.hnmod`** (`mixins/`): the mixin build for Starling 0.8.0.
  Frozen — no new work goes here; new work is the `.smod` above. It
  drew the bar itself (background, dots, heads) instead of painting
  over vanilla's bar, and it merged loaded player mobs with the
  waypoints, which the `.smod` cannot do yet (the client API cannot map
  a loaded entity to a player UUID).

## Layout

- `smod/`: the 1.1.1 native `.smod` (Rust crate on the Sunrise mod API):
  `src/engine.rs` is the shared logic with its unit tests,
  `src/lib.rs` the hooks.
- `mixins/locator_heads/`: the frozen 1.0.0 mixin build — the mod's own
  crate with its unit tests, one small hook adapter per hook point, and
  `horizon-mixin.toml` saying where each hook goes.
- `compatibility.json`: the Horizon and horizon-mixins pins.
- `tools/package.py`: makes the `.hnmod`.
- `tools/submit.py`: compiles it on a build server.
- `horizon-registry.toml`: name, summary, description, authors and license for the Horizon registry entry.

## License

MIT, see [LICENSE](LICENSE).
