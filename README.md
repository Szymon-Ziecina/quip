# Quip

A tiny AI bar for Hyprland. Press a key, type one line, press Enter. Quip answers right there, opens the right page, or runs a command, then gets out of the way.

![An answer, the command search and the built-in help](assets/screenshot.png)

- **Quick.** The window waits hidden, uses no CPU while it does, and accepts typing as soon as it opens.
- **Answers and actions.** "Why is the sky blue?" gets an answer. "Find me a video about brake pads" opens the search in your browser.
- **Commands with suggestions.** Volume, screenshots, apps, web searches, a calculator and a shell, with typo-tolerant completion.
- **Adjusts itself.** Ask it to "make the bar wider" or "use duckduckgo".
- **No API key.** It uses [Claude Code](https://code.claude.com/docs) with your existing login. Questions count towards your plan's limits.

Written in Rust with GTK 4 and gtk4-layer-shell.

## Will it run on my system?

Quip was built for one laptop running CachyOS (Arch), Hyprland 0.57 and the [Caelestia](https://github.com/caelestia-dots/shell) shell. **That is the only setup it has been tested on.**

| System | What to expect |
|---|---|
| Arch-based, Hyprland, Caelestia | Everything except [a few personal commands](#personal-commands) |
| Arch-based, Hyprland, no Caelestia | Bar, answers, searches, calculator and shell should work. Colours stay at the built-in dark theme, and the commands marked *Caelestia* below fail with a message |
| Other distributions with Hyprland | Should work if the versions below are met. Untested |
| Sway, KDE Plasma and other Wayland desktops with layer shell | May work. Untested. Closing on an outside click relies on Hyprland |
| GNOME | No: it doesn't support layer shell |
| X11, Windows, macOS | No |

**Required**

- 64-bit Intel or AMD processor for the ready-made download (other processors: try building from source)
- glibc 2.39 or newer, also for the download only
- GTK 4.18 or newer
- gtk4-layer-shell (tested with 1.3)
- [Claude Code](https://code.claude.com/docs), installed and logged in: `claude` has to work in your terminal. Without it, everything but the AI still works

This rules out the ready-made download on Ubuntu 24.04, Debian 12 and older: their GTK is too old.

**Optional**

| Package (Arch name) | Used for |
|---|---|
| `ttf-jetbrains-mono-nerd` | The intended font |
| `libqalculate` | The calculator, `=` |
| `xdg-utils` | Opening pages and the settings file |
| `wireplumber` | `/vol`, `/mute` |
| `networkmanager`, `bluez-utils` | `/wifi`, `/bt` |
| `hyprpicker` | `/pick` |
| `foot` | `/term` |

## Install

### 1. Dependencies

On Arch:

```sh
sudo pacman -S --needed gtk4 gtk4-layer-shell libqalculate xdg-utils ttf-jetbrains-mono-nerd
```

### 2. Quip

**Ready-made:** download the archive from [Releases](https://github.com/Szymon-Ziecina/quip/releases/latest), then:

```sh
tar xf quip-*-x86_64-linux.tar.gz
cd quip-*-x86_64-linux
install -Dm755 -t ~/.local/bin quip quip-daemon
```

**From source,** with Rust 1.93 or newer:

```sh
git clone https://github.com/Szymon-Ziecina/quip.git
cd quip
cargo build --release
install -Dm755 -t ~/.local/bin target/release/quip target/release/quip-daemon
```

Keep the two programs in the same folder: `quip` is the small one your key runs, and it starts `quip-daemon`, which is the window.

### 3. A key, and start at login

Hyprland with a Lua config:

```lua
hl.bind("SUPER + SPACE", hl.dsp.exec_cmd("~/.local/bin/quip toggle"))
hl.on("hyprland.start", function() hl.exec_cmd("~/.local/bin/quip daemon") end)
```

Hyprland with `hyprland.conf`:

```ini
bind = SUPER, SPACE, exec, ~/.local/bin/quip toggle
exec-once = ~/.local/bin/quip daemon
```

Quip animates itself. If it seems to animate twice, turn off Hyprland's animations for the layer namespace `quip`.

## Use

Type `help` and press Enter for a short guide. The first character decides what happens:

| Start with | What it does | Example |
|---|---|---|
| nothing | Ask, open a page, change a setting | `convert this recipe to grams: 2 cups flour` |
| `/` | Control the laptop, or start an app | `/vol 40`, `/firefox` |
| `?` | Search the web, optionally with an engine | `?yt cats` |
| `=` | Calculate and convert, Enter copies | `=80 usd to pln` |
| `$` | Run a shell command in your home folder, for at most 30 s | `$ df -h` |
| `:` | Control Quip and the conversation | `:tr german good morning` |

| Key | |
|---|---|
| Enter / Shift + Enter | Send / new line |
| Tab | Complete |
| Up, Down | Pick from the list, or bring back earlier questions |
| Esc | One step back: leave a prefix, stop an answer, shrink, close |
| Ctrl + C / Ctrl + L | Copy the answer / new conversation |

### Quip commands

| Command | |
|---|---|
| `:help [word]` | The guide, or find a command |
| `:web question` | Answer from a web search |
| `:deep question` | Ask a stronger model |
| `:tr [language] text`, `:fix text` | Translate, correct spelling |
| `:sum`, `:clip question` | Summarise the clipboard, ask about it |
| `:copy`, `:copycode` | Copy the last answer, or only its code |
| `:retry`, `:stop`, `:new` | Ask again, stop, forget the conversation |
| `:full [question]` | Continue on claude.ai |
| `:pin` | Stay open |
| `:history [word]` | Earlier questions |
| `:config`, `:reload`, `:quit` | Settings, reload them, stop Quip |

### Laptop commands

| Command | Needs |
|---|---|
| `/open app`, `/kill program` | |
| `/vol`, `/mute` | WirePlumber |
| `/wifi`, `/bt` | NetworkManager, BlueZ |
| `/sleep`, `/reboot`, `/shutdown` | systemd (`/sleep` also needs hibernation set up) |
| `/logout` | uwsm |
| `/pick`, `/term` | hyprpicker, foot |
| `/brightness`, `/play`, `/next`, `/prev`, `/lock`, `/shot`, `/shotarea`, `/rec`, `/recarea`, `/dnd`, `/game`, `/dark`, `/light`, `/wall` | *Caelestia* |

`/reboot`, `/shutdown`, `/logout` and `/kill` ask for a second Enter.

#### Personal commands

`/awake`, `/touch`, `/phone`, `/ring`, `/send`, `/battery` and `/claude` call scripts or a Hyprland setup from the author's own laptop. They won't work elsewhere. You can add your own commands instead, see below.

## Settings

Ask Quip to change them, or type `:config` to open `~/.config/quip/config.toml`. Changes apply when you save. Everything has a default, so the file is optional.

| Setting | Default | |
|---|---|---|
| `search` | `"g"` | Default search engine for `?` |
| `model`, `deep_model` | `"haiku"`, `"sonnet"` | Models for normal answers and `:deep` |
| `keep_chat` | `false` | Keep the conversation for ten minutes after closing |
| `width`, `margin` | `460`, `26` | Size and distance to the screen edges, in pixels |
| `font_size` | `13` | |
| `max_height` | `60` | How much of the screen the card may fill, in percent |

```toml
[engines]
mdn = "https://developer.mozilla.org/en-US/search?q=%s"   # ?mdn flexbox

[commands]
notes = ["code", "/home/you/notes"]                       # /notes
```

Colours come from Caelestia's current scheme and follow it live.

## Privacy and safety

- Questions go to Anthropic through Claude Code. Clipboard text is sent only with `:sum` and `:clip`.
- The AI has no access to your files or programs, and can't run `/` or `$` commands. It can only answer, open `http(s)` pages, start a search and change the settings above, each checked by Quip first. With `:web` it can also search the web.
- The last 200 questions are kept in `~/.local/state/quip/history`, readable only by you. Answers aren't stored.

## Problems

| What you see | Try |
|---|---|
| The key does nothing | Run `~/.local/bin/quip-daemon --show` in a terminal and read the error |
| "Can't start Claude Code" or a login message | Run `claude` in a terminal and log in |
| "No connection" | Check the network. `/`, `=` and `$` still work |
| Quip is stuck | `~/.local/bin/quip quit`, then press the key again |

**Uninstall:** remove the lines from your Hyprland config, then:

```sh
~/.local/bin/quip quit
rm ~/.local/bin/quip ~/.local/bin/quip-daemon
rm -r ~/.config/quip ~/.local/state/quip
```

## Development

```sh
cargo build --profile quick     # faster builds while working on it
cargo test
quip-daemon --print-prompt      # everything the assistant is told
```

`src/main.rs` is the client, `src/daemon/` the window. The commands are one table in `src/daemon/commands.rs`, and the suggestions, the help and the assistant's knowledge are all made from it.
