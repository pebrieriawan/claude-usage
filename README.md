# Claude Usage

A small Windows tray widget for your Claude Code session and weekly limits, and how many tokens each model used. Built in **Rust** with **Slint**, it runs as a native Windows app with no browser engine and no runtime, so it stays at about 5 MB of memory and 0% CPU while idle. Local only.

<p align="center">
  <a href="https://github.com/pebrieriawan/claude-usage/releases/latest"><img src="https://img.shields.io/github/v/release/pebrieriawan/claude-usage?label=release&color=007EC6" alt="Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/pebrieriawan/claude-usage?color=97CA00" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2011-0078D4" alt="Platform: Windows 11">
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/built%20with-Rust-B7410E?logo=rust&logoColor=white" alt="Built with Rust"></a>
  <a href="https://slint.dev"><img src="https://img.shields.io/badge/made%20with-Slint-2379F4?logo=slint&logoColor=white" alt="Made with Slint"></a>
</p>

<table align="center">
  <tr>
    <td align="center"><img src="docs/images/hero-tank-light.png" width="200" alt="Tank view in the light theme"><br><sub>Tank light</sub></td>
    <td align="center"><img src="docs/images/hero-tank-dark.png" width="200" alt="Tank view in the dark theme"><br><sub>Tank dark</sub></td>
    <td align="center"><img src="docs/images/hero-bar-light.png" width="200" alt="Bar view in the light theme"><br><sub>Bar light</sub></td>
    <td align="center"><img src="docs/images/hero-bar-dark.png" width="200" alt="Bar view in the dark theme"><br><sub>Bar dark</sub></td>
  </tr>
</table>

<p align="center">
  <br>
  <a href="https://github.com/pebrieriawan/claude-usage/releases/latest"><img src="https://img.shields.io/badge/Download-Windows%20v1.0.0-2F6FD0?style=for-the-badge" alt="Download for Windows, v1.0.0"></a>
</p>

## At a glance

- **Light.** 5.4 MB of memory with the panel open, 1.5 MB as a pill, and 0% CPU, measured in Task Manager after 30 s idle.
- **Local only.** No account, no sign-in, no server, and 0 Mbps of network.
- **Always in view.** Sits in a corner of the screen and lives in the tray, not the taskbar.
- **Live.** New usage and new limits show up within a second.

<table align="center">
  <tr>
    <td align="center"><img src="docs/images/ram-open.png" width="400" alt="Task Manager: Claude Usage with the panel open, 0% CPU, 5.4 MB memory, 0 MB/s disk, 0 Mbps network"><br><sub>Open panel</sub></td>
    <td align="center"><img src="docs/images/ram-pill.png" width="400" alt="Task Manager: Claude Usage collapsed to a pill, 0% CPU, 1.5 MB memory, 0 MB/s disk, 0 Mbps network"><br><sub>Collapsed pill</sub></td>
  </tr>
</table>

## Features

<table>
  <tr>
    <td width="1000" align="center" valign="middle"><img src="docs/images/feature-models.gif" width="240" alt="The Models chart: the pointer moves along the line with the hover card, one model is clicked into focus, then the range switches to Last 30 days, Last 7 days and back to All time"></td>
    <td width="1000" valign="middle">
      <h3>Models chart</h3>
      <p><b>See which model eats your tokens.</b></p>
      <p>Tokens per day, week, month or quarter for each model, over All time, the last 30 days or the last 7 days. The top 3 models show their input, output and cache. Hover a point for its figures, or click a model to focus on it.</p>
    </td>
  </tr>
  <tr>
    <td width="1000" valign="middle">
      <h3>Stats</h3>
      <p><b>Your habits, at a glance.</b></p>
      <p>An activity calendar, plus favorite model, total tokens, sessions, active days, most active day, longest session and streaks, over All time, the last 30 days or the last 7 days. Hover a day for its tokens and sessions.</p>
    </td>
    <td width="1000" align="center" valign="middle"><img src="docs/images/feature-stats.gif" width="240" alt="The Stats tab: the pointer moves across the activity calendar and each day shows its tokens and sessions, then the range switches to Last 30 days, Last 7 days and back to All time"></td>
  </tr>
  <tr>
    <td width="1000" align="center" valign="middle"><img src="docs/images/feature-banners.gif" width="240" alt="Banners under the limits: a pace warning, a limit getting high, a fresh reset, and plenty left before the reset"></td>
    <td width="1000" valign="middle">
      <h3>Smart banners</h3>
      <p><b>A heads-up before you hit the wall.</b></p>
      <p>One banner at a time under the limits: a limit getting high, a session or week burning too fast, a fresh reset, or a week ending with plenty left.</p>
    </td>
  </tr>
  <tr>
    <td width="1000" valign="middle">
      <h3>Playful messages</h3>
      <p><b>It talks like a friend, not a dashboard.</b></p>
      <p>Each situation has a few playful lines that rotate, all listed in <a href="src/notice.rs"><code>src/notice.rs</code></a>. Turn off <i>Playful messages</i> and the banners switch to plain wording; the late-night one is playful only and no longer shows. Red limit warnings always stay plain.</p>
    </td>
    <td width="1000" align="center" valign="middle"><img src="docs/images/feature-playful.gif" width="240" alt="A playful banner, then Playful messages is turned off in Settings and the same banner switches to plain wording"></td>
  </tr>
  <tr>
    <td width="1000" align="center" valign="middle"><img src="docs/images/feature-menu.gif" width="240" alt="The menu opens, then the moon button switches the panel to the dark theme and back"></td>
    <td width="1000" valign="middle">
      <h3>Menu and settings</h3>
      <p><b>Make it yours in two clicks.</b></p>
      <p>Switch between tank and bar, light and dark, and the three sizes. Turn on <i>Always on top</i>, <i>Lock position</i> or <i>Launch at startup</i>.</p>
    </td>
  </tr>
  <tr>
    <td width="1000" valign="middle">
      <h3>One-click setup</h3>
      <p><b>Connect once, undo anytime.</b></p>
      <p>Connect sets the widget as Claude Code's status line after backing up your settings. A status line you already had keeps working, and <b>Disconnect</b> puts everything back.</p>
    </td>
    <td width="1000" align="center" valign="middle"><img src="docs/images/feature-setup.gif" width="240" alt="Connect is clicked and the limits appear, then Settings, Disconnect Claude Code, and the panel shows Not connected"></td>
  </tr>
  <tr>
    <td width="1000" align="center" valign="middle"><img src="docs/images/feature-pill.gif" width="240" alt="A double-click collapses the panel into a pill with both percentages, and a click on the pill expands it again"></td>
    <td width="1000" valign="middle">
      <h3>Collapse to pill</h3>
      <p><b>Out of the way, still in view.</b></p>
      <p>Double-click the panel to shrink it into a pill that keeps both percentages, and click the pill to open it again. It lives in the tray, with no taskbar button and no Alt+Tab entry.</p>
    </td>
  </tr>
</table>

## Three sizes

Each size has its own layout, and the widget scales down when the screen is too small. Shown at the same scale.

<table align="center">
  <tr>
    <td width="26.8%" align="center" valign="top"><img src="docs/images/size-compact.png" width="100%" alt="Compact size, 300 px wide"><br><sub>Compact 300px</sub></td>
    <td width="30.7%" align="center" valign="top"><img src="docs/images/size-standard.png" width="100%" alt="Standard size, 350 px wide"><br><sub>Standard 350px</sub></td>
    <td width="42.5%" align="center" valign="top"><img src="docs/images/size-spacious.png" width="100%" alt="Spacious size, 500 px wide"><br><sub>Spacious 500px</sub></td>
  </tr>
</table>

## Design highlights

- **Calm motion.** Animations run at up to 60 fps and stop completely when idle. Windows' *Animation effects* setting turns them off.
- **Fast response.** Collapse and expand start within one frame of the click.
- **Corners and edges.** Sits flush against any screen edge, collapses toward its nearest corner, and is pulled back if dragged off screen.
- **Readable charts.** Monotone curves, a dotted grid, a minimum height for tiny usage, and a hover card that never covers the guide line.
- **Crisp at any scale.** Layout and text follow the display's DPI.

## Security and privacy

- **No network.** The widget makes no requests. *Open usage in browser* only opens claude.ai in your browser when you click it.
- **Your login is never read.** It never opens `~/.claude/.credentials.json` and never handles tokens or passwords.
- **Reads:** usage fields in `~/.claude/projects/**/*.jsonl`, `~/.claude/stats-cache.json`, the plan name in `~/.claude.json`, and the limits Claude Code hands to its status line.
- **Writes:** its own folder `%LOCALAPPDATA%\ClaudeUsage`. It changes `~/.claude/settings.json` only when you press **Connect**, only the `statusLine` key, after a backup. **Disconnect** restores it.
- **No admin rights.** Per-user install. *Launch at startup* is one value under `HKCU\...\Run`.

## Install

1. Download `ClaudeUsage-Setup-1.0.0.exe` (7 MB) from [Releases](https://github.com/pebrieriawan/claude-usage/releases/latest) and run it. It installs for your user only, with no admin rights. The installer is not signed, so SmartScreen may ask: choose *More info*, then *Run anyway*.
2. On first start, choose **Connect** so the limits reach the widget. A status line you already had keeps working. **Skip** changes nothing; Models and Stats still work.
3. To undo, open the menu, then Settings, then **Disconnect Claude Code**. Uninstalling asks the same.

Requires Windows 11 (64-bit) and Claude Code. Limits appear once Claude Code has updated its status line.

## Build from source

Needs Visual Studio Build Tools 2022 (*Desktop development with C++*), Rust via [rustup](https://rustup.rs), and [Inno Setup 6](https://jrsoftware.org/isinfo.php) for the installer.

```powershell
cargo build --release
cargo test
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
```

Useful commands:

- `claude-usage.exe --summary [7d|30d|all]` prints usage totals in the console.
- `claude-usage.exe --demo main` opens the widget with made-up data and touches no files.

A self-test that drives the real window is available with `--features selftest`; `--selftest look` compares every state with `tests/look`. `scripts\cargo-guard.ps1` caps build memory at 2 GB.

## Patched Slint renderer

`vendor/i-slint-renderer-software` is Slint 1.19.1's software renderer with one fix in `path.rs`: translucent paths were blended twice where dirty rectangles overlapped, leaving darker marks. The patch draws each pixel once and can go once Slint ships the fix. See [vendor/README.md](vendor/README.md).

## License

[MIT](LICENSE), except `vendor/`, which keeps Slint's licenses. Built with [Slint](https://slint.dev) under its Royalty-free license.

---

<p align="center">
  <a href="https://slint.dev">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.png">
      <img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.png" alt="Made with Slint" height="40">
    </picture>
  </a>
</p>

<p align="center"><sub>Unofficial. Not affiliated with or endorsed by Anthropic.<br>Claude is a trademark of Anthropic.</sub></p>
