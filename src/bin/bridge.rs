//! `claude-usage-bridge.exe`: the command Claude Code runs as its status line.
//!
//! A separate console program, because the widget is a GUI-subsystem exe whose
//! stdin/stdout are not reliably connected when Claude Code starts it. It takes
//! no arguments. All logic lives in `claude_usage::statusline`.

fn main() {
    std::process::exit(claude_usage::statusline::run());
}
