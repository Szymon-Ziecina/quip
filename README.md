# Quip

A tiny AI bar for Hyprland. Press a key, type one line, press Enter. Quip answers right there, opens the right page, or runs a command, then gets out of the way.

![A conversation, the built-in help, and a translation with a shell command](assets/screenshot.png)

- **Quick.** The window waits hidden, uses no CPU while it does, and accepts typing as soon as it opens.
- **Answers and actions.** "Why is the sky blue?" gets an answer. "Find me a video about brake pads" opens the search in your browser.
- **Commands with suggestions.** Volume, screenshots, apps, web searches, a calculator and a shell, with typo-tolerant completion.
- **Adjusts itself.** Ask it to "make the bar wider", "use duckduckgo" or "open with ctrl alt q".
- **Your choice of AI.** Your own API key (Claude, OpenAI and compatible services), Claude Code with its login, or a local AI such as Ollama.

Written in Rust with GTK 4 and gtk4-layer-shell.

## Will it run on my system?

Quip is in daily use on Arch-based Linux (CachyOS) with Hyprland 0.57 and the [Caelestia](https://github.com/caelestia-dots/shell) shell.

| System | What to expect |
|---|---|
| Hyprland with Caelestia | Fully supported |
| Hyprland without Caelestia | Works. Colours stay at the built-in dark theme, and the commands marked *Caelestia* below fail with a message |
| Sway | Works. You [bind the key yourself](#4-the-key) |
| KDE Plasma and other Wayland desktops with layer shell | May work. Untested |
| GNOME | No: it doesn't support layer shell |
| X11, Windows, macOS | No |

Version 0.3.1 was also tried in virtual machines without Caelestia: installing, opening and closing with the key, typing, a shell command, pinning. Answers from an AI weren't part of it.

| Distribution | Desktop | Installed from |
|---|---|---|
| Arch Linux | Hyprland 0.57 | Arch package |
| openSUSE Tumbleweed | Hyprland 0.57 | Source |
| Ubuntu 26.04 | Hyprland 0.53 with `hyprland.conf` | Source |
| Fedora 44 | Sway | Source |
| Debian 13 | Sway | Ready-made download |

**Required**

- 64-bit Intel or AMD processor for the ready-made download (other processors: try building from source)
- glibc 2.39 or newer, also for the download only
- GTK 4.18 or newer
- gtk4-layer-shell (tested with 1.3)
- An API key or one of the other AIs [below](#choose-the-ai). Without any, everything but the answers still works

This rules out the ready-made download on Ubuntu 24.04, Debian 12 and older: their GTK is too old.

**Optional**

| Package (Arch name) | Used for |
|---|---|
| `ttf-jetbrains-mono-nerd` | The intended font |
| `ttf-material-symbols-variable` | Icons. Without it, Quip shows words instead |
| `curl` | Answers with an API key or a local AI |
| `libqalculate` | The calculator, `=` |
| `xdg-utils` | Opening pages and the settings file |
| `wireplumber` | `/vol`, `/mute` |
| `networkmanager`, `bluez-utils` | `/wifi`, `/bt` |
| `hyprpicker` | `/pick` |
| `foot` | `/term` |

## Install

**Arch-based systems:** build and install a package, then continue with [Start at login](#3-start-at-login):

```sh
sudo pacman -S --needed base-devel git
git clone https://github.com/Szymon-Ziecina/quip.git
cd quip/packaging/arch
makepkg -si
```

The programs are then in `/usr/bin`, so write `quip` wherever this page says `~/.local/bin/quip`.

### 1. Dependencies

| System | Command |
|---|---|
| Arch | `sudo pacman -S --needed gtk4 gtk4-layer-shell curl libqalculate xdg-utils ttf-jetbrains-mono-nerd` |
| Debian 13, Ubuntu 26.04 | `sudo apt install libgtk-4-1 libgtk4-layer-shell0 curl qalc xdg-utils` |
| Fedora | `sudo dnf install gtk4 gtk4-layer-shell curl qalculate xdg-utils` |

### 2. Quip

**Ready-made:** download the archive from [Releases](https://github.com/Szymon-Ziecina/quip/releases/latest), then:

```sh
tar xf quip-*-x86_64-linux.tar.gz
cd quip-*-x86_64-linux
install -Dm755 -t ~/.local/bin quip quip-daemon
```

**From source,** with Rust 1.93 or newer. Debian 13 has an older one, so use the download there.

| System | Needed to build |
|---|---|
| Arch | `sudo pacman -S --needed base-devel git rust` |
| Ubuntu 26.04 | `sudo apt install git cargo pkg-config libgtk-4-dev libgtk4-layer-shell-dev` |
| Fedora | `sudo dnf install git cargo gcc gtk4-devel gtk4-layer-shell-devel` |
| openSUSE | `sudo zypper install git cargo gcc gtk4-devel gtk4-layer-shell-devel` |

```sh
git clone https://github.com/Szymon-Ziecina/quip.git
cd quip
cargo build --release
install -Dm755 -t ~/.local/bin target/release/quip target/release/quip-daemon
```

Keep the two programs in the same folder: `quip` is the small one your key runs, and it starts `quip-daemon`, which is the window.

**Updating:** install the new version the same way, then run `~/.local/bin/quip quit` and `~/.local/bin/quip show`. Coming from 0.1, you can remove your own line that binds Super + Space. Coming from 0.2 or older, type `:ai claude` if you use Claude Code: an API key is now the default. The choices `anthropic` and `openai` are replaced by `api`, and `[openai]` by `[api]`.

### 3. Start at login

Hyprland with a Lua config:

```lua
hl.on("hyprland.start", function() hl.exec_cmd("~/.local/bin/quip daemon") end)
```

Older Hyprland with `hyprland.conf` (0.57 ignored this file when tested):

```ini
exec-once = ~/.local/bin/quip daemon
```

Sway:

```
exec ~/.local/bin/quip daemon
bindsym Mod4+space exec ~/.local/bin/quip toggle
```

To start it right away, run `~/.local/bin/quip daemon &` once in a terminal.

### 4. The key

**Super + Space** opens and closes the bar. Quip registers it with Hyprland by itself, so there is nothing to set up. If that combination already does something else, Quip leaves it alone and you choose another.

To change it, ask Quip ("open with ctrl alt q"), or edit the settings:

```toml
key = "CTRL + ALT + Q"
```

It takes `SUPER`, `CTRL`, `ALT` and `SHIFT` with a key, or a single special key such as `F12` or `XF86Assistant`. Set it to `"none"` to bind a key yourself, which is also the way on other desktops: make it run `~/.local/bin/quip toggle`.

### Choose the AI

Until an AI is set up, Quip shows these steps when it opens. Everything that doesn't need an AI works without it.

**With an API key (the default):**

1. Type `:config` and fill in the address of the service and the exact name of a model, then save:

   ```toml
   [api]
   url = "https://api.anthropic.com/v1"
   model = "haiku"
   ```

2. Copy your API key from the service's website and type `:key` into the bar.

| Service | `url` | `model` |
|---|---|---|
| Claude | `https://api.anthropic.com/v1` | `haiku`, `sonnet`, `opus` or a full name |
| OpenAI | `https://api.openai.com/v1` | Exact name |
| OpenRouter | `https://openrouter.ai/api/v1` | Exact name, like `vendor/model` |
| Any other "OpenAI-compatible" service | See its documentation | Exact name |

`:key` takes the key from the clipboard, so it never shows on the screen, and stores it in `~/.local/share/quip/`, readable only by you. Each address has its own key, so a key is never sent to another service. `:key delete` removes it. If you use a clipboard history, delete the key there too. Without a saved key, `ANTHROPIC_API_KEY` or `OPENAI_API_KEY` is used for Claude or OpenAI if it is set where Quip starts.

**Without a key,** type one of these into the bar. The choice is remembered, and `:ai api` goes back.

| Command | Who answers | You need |
|---|---|---|
| `:ai claude` | Claude Code with its login. Counts towards your plan's limits | [Claude Code](https://code.claude.com/docs), logged in: `claude` has to work in your terminal |
| `:ai local` | An AI on your computer | [Ollama](https://ollama.com), LM Studio, llama.cpp or another server with an OpenAI-compatible interface, running and with a model |

**Local AI:** the first installed model answers unless you name one: `:ai local llama3.2`. Quip's instructions take about 2,000 tokens, so give the model a context of at least 8,000. Small models follow them less reliably, for example when opening pages. For servers other than Ollama, set the address:

```toml
[local]
url = "http://localhost:1234/v1"   # LM Studio
```

**Tested so far:** `claude` is in daily use. The other two were tested against a stand-in server and for their error messages, not yet with a real account or model. Reports are welcome.

`:web` needs Claude, through an API key or Claude Code.

### Animations

Quip animates itself. If it seems to animate twice, turn off Hyprland's animations for the layer namespace `quip`.

## Use

Type `help` and press Enter for a short guide. The first character decides what happens:

| Start with | What it does | Example |
|---|---|---|
| nothing | Ask, open a page, change a setting | `convert this recipe to grams: 2 cups flour` |
| `/` | Control the computer, or start an app | `/vol 40`, `/firefox` |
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
| `:pin` | Stay open while you work in other windows. Click the bar to type in it again |
| `:history [word]` | Earlier questions |
| `:ai [name] [model]`, `:key` | [Choose the AI](#choose-the-ai), save its API key |
| `:config`, `:reload`, `:quit` | Settings, reload them, stop Quip |

### System commands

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

You can add your own, see [Custom commands](#custom-commands).

## Settings

Ask Quip to change them, or type `:config` to open `~/.config/quip/config.toml`. Changes apply when you save. Everything has a default, so the file is optional.

| Setting | Default | |
|---|---|---|
| `key` | `"SUPER + SPACE"` | Opens and closes the bar, see [The key](#4-the-key) |
| `provider` | `"api"` | Who answers, see [Choose the AI](#choose-the-ai) |
| `search` | `""` | Default search engine, for example `"ddg"`. While empty, Quip asks at the first search |
| `model`, `deep_model` | `"haiku"`, `"sonnet"` | Claude models for normal answers and `:deep`. The sections `[api]` and `[local]` have their own |
| `language` | `"English"` | Your language, which `:tr` translates into |
| `keep_chat` | `false` | Keep the conversation for ten minutes after closing |
| `width`, `margin` | `460`, `26` | Size and distance to the screen edges, in pixels |
| `font_size` | `13` | |
| `max_height` | `60` | How much of the screen the card may fill, in percent |

Colours come from Caelestia's current scheme and follow it live.

### Search engines

The first search that needs a default engine shows a list in the chat: Google, DuckDuckGo, Bing, Brave Search, Startpage, Ecosia, Qwant, or a custom address. Pick with the arrow keys, a number or a click. The choice is saved as `search`. To choose again, set it to `""`, or ask Quip to "use duckduckgo". Searches that name an engine, like `?yt cats`, don't need a default.

More engines can be added, with `%s` where the words go:

```toml
[engines]
mdn = "https://developer.mozilla.org/en-US/search?q=%s"   # ?mdn flexbox
```

### Custom commands

```toml
[commands]
notes = ["code", "~/notes"]   # /notes

# /lamp, /lamp on, /lamp off
lamp = { run = ["~/bin/lamp", "%s"], help = "Desk lamp", options = ["on", "off"], default = "toggle" }
```

The short form starts a program and hides the bar. The long form shows the result and has these fields:

| Field | |
|---|---|
| `run` | The program and its arguments. `%s` is replaced by what is typed after the name |
| `help` | Description in the suggestion list |
| `options` | Accepted arguments |
| `default` | Used for `%s` when nothing is typed. Without it, the argument is required |
| `status` | A command that prints the new state, shown as the result. `1` and `0` are shown as on and off |
| `error` | Message to show if it fails |
| `hide` | `true` hides the bar instead of showing the result |

Commands are started directly, not through a shell. For security, the AI can't add or change them.

## Privacy and safety

- Questions go only to the AI you chose: the address in the settings, or Anthropic with Claude Code. With a local AI they stay on your computer. After switching, the new AI doesn't see the earlier conversation. Clipboard text is sent only with `:sum` and `:clip`.
- The AI has no access to your files or programs, and can't run `/` or `$` commands. It can only answer, open `http(s)` pages, start a search and change settings, each checked by Quip first. It can't choose which AI answers, change addresses or see API keys. With `:web` it can also search the web.
- The last 200 questions are kept in `~/.local/state/quip/history`, readable only by you. Answers aren't stored.

## Problems

| What you see | Try |
|---|---|
| The key does nothing | Is Quip running? `~/.local/bin/quip show` starts it. If the bar opens, the combination is probably taken: choose another |
| Nothing opens at all | Run `~/.local/bin/quip-daemon --show` in a terminal and read the error |
| "Can't start Claude Code" or a login message | Run `claude` in a terminal and log in |
| "Can't reach the local AI" | Start its server, for example `ollama serve`, and check the address in `:config` |
| "No connection" | Check the network. `/`, `=` and `$` still work |
| Quip is stuck | `~/.local/bin/quip quit`, then press the key again |

**Uninstall:** remove the lines from your Hyprland config. If you installed the Arch package, run `quip quit` and `sudo pacman -Rns quip`. Otherwise:

```sh
~/.local/bin/quip quit
rm ~/.local/bin/quip ~/.local/bin/quip-daemon
```

Settings, saved keys and history are in `~/.config/quip`, `~/.local/share/quip` and `~/.local/state/quip`. Delete those folders too if you don't want to keep them.

## Development

```sh
cargo build --profile quick                   # fast incremental build
cargo test
cargo fmt && cargo clippy --all-targets
target/quick/quip-daemon --print-prompt       # the assistant's full system prompt
QUIP_TRACE=1 target/quick/quip-daemon --show  # log frame timings
```

Only one daemon can run at a time, so stop an installed one first with `quip quit`.

| Path | |
|---|---|
| `src/main.rs`, `src/ipc.rs` | The `quip` client and its socket connection to the daemon |
| `src/daemon/app.rs` | Window, application state and events |
| `src/daemon/app/actions.rs` | What happens when input is submitted |
| `src/daemon/card.rs`, `transcript.rs`, `animation.rs` | Drawing and animation |
| `src/daemon/commands.rs` | The command table and suggestions |
| `src/daemon/system.rs` | What each `/` command runs |
| `src/daemon/assistant.rs` | The conversation, through Claude Code or an API |
| `src/daemon/api.rs`, `api_key.rs` | Requests to AI services, and the stored keys |
| `src/daemon/hotkey.rs` | Registers the key with Hyprland |
| `src/daemon/config.rs` | Settings |
| `assistant/system-prompt.txt` | The assistant's base prompt. `help.rs` adds the commands and settings |

**Adding a command:** add a row to `COMMANDS` in `commands.rs` and its action in `system.rs` (`/`) or `app/actions.rs` (`:`). Suggestions, help and the assistant's knowledge are generated from the table.

**Security rules to keep:** never pass user input or assistant output to a shell (except `$`, which is typed by the user), validate every action the assistant requests, and set `allow_actions` to `false` for prompts that contain untrusted text.

## License

[MIT](LICENSE)
