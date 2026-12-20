# Kotam

[Türkçe](README.tr.md)

Kotam is a lightweight Windows 11 tray application showing remaining AI subscription quotas, reset times and the last 24 hours of quota history. Installed providers refresh independently. The panel is a short, right-aligned flyout like Windows Quick Settings: each subscription is a compact card with its plan, pace and remaining percentage, and every window shows a progress bar with a mark for the expected remaining quota at an even spending pace.

![Kotam English panel](docs/panel-en.png)

Click a card (or Tab to it and press Enter or Space) to expand it: reset times, request counts, extra usage, warnings and the last 24 hours appear. One card is open at a time.

![Kotam panel with an expanded card](docs/panel-expanded.png)

![Kotam tray icons](docs/icons.png)

[Light tray icons](docs/icons-light.png).

Screenshots contain synthetic example data. The panel previews use the solid fallback background. On supported Windows 11 systems, the live panel uses the system acrylic backdrop. While the panel is not the foreground window it uses the solid background instead of acrylic. [Light panel](docs/panel-en-light.png) · [Turkish panel](docs/panel.png).

## Taskbar widget

The widget appears directly beside the notification area of the primary Windows 11 taskbar. Each selected subscription has a single-colour ring showing the lowest valid remaining quota with the provider's initial letter in the middle, and a percentage (or a credit balance). The ring takes the taskbar text colour; only below 20 % remaining does it turn to the warning colour, and below 10 % to the critical colour. Hover for reset times (a Windows 11 style tooltip appears after a short delay), left-click to toggle the details panel, and right-click for the same menu as the tray icon. The widget follows DPI and system theme, and uses rings alone when space is limited.

![Kotam taskbar widget (synthetic example data)](docs/taskbar.png)

[Light taskbar widget](docs/taskbar-light.png).

Enable or disable the widget and select subscriptions from the Kotam menu. The default is up to three detected subscriptions. If the taskbar widget cannot be created, quota icons appear in the tray. One Kotam logo icon provides access to the menu and Exit. The widget supports the primary monitor only. When many applications are open, it may switch to compact rings or hide to leave room for taskbar buttons. Set `gorev_cubugu = false` to disable it. Existing users can clear `tepside = []` to avoid duplicate quota icons while the widget is enabled.

To render the widget from synthetic JSON without connecting to the taskbar:

```powershell
./kotam.exe --gosterge-png ./taskbar.png --ornek tests/ornekler/gosterge.json --dil en
```

This writes 1x and @1.5x PNG files. Add `--acik` for the light theme. The same option is available for `--panel-png` and `--simge-png`. `--panel-png` also accepts `--genislet <pool key>` (for example `--genislet codex`) to render that card expanded.

## Supported providers

| Provider | Detection and data source | Minimum refresh |
| --- | --- | --- |
| Claude Code | Local installation directory or credential/cache file. Reads `%USERPROFILE%/.claude/.credentials.json` (OAuth access token and subscription type), calls `GET https://api.anthropic.com/api/oauth/usage` with the OAuth beta header. Falls back to `%USERPROFILE%/.claude.json` → `cachedUsageUtilization`. Cache older than 45 minutes is unknown. Kotam never refreshes expired tokens. HTTP 429 delays attempts according to `Retry-After`, from 15 minutes to 2 hours. While waiting, a fresh `.claude.json` cache is preferred; otherwise the last valid reading is kept for at most 45 minutes. | 3 min |
| Codex | `$CODEX_HOME` (defaults to `%USERPROFILE%/.codex`) or CodexBar snapshot. Reads `%APPDATA%/CodexBar/codex-accounts/snapshots.json` first, then the newest timestamped core rate-limit event in the 40 most recently modified `sessions/**/*.jsonl` files. No network. Measurements older than 45 minutes are unknown. Multiple CodexBar accounts require selection. | Global interval |
| Antigravity | `agy.exe` on PATH or `%LOCALAPPDATA%/agy/bin/agy.exe`. Runs `agy -p /usage --output-format json` with a 30-second timeout. Accepts successful quota-command responses with no model turns/tokens. | 5 min |
| GitHub Copilot | `gh.exe` on PATH. Runs `gh api copilot_internal/user --hostname github.com` through the active GitHub CLI account or configured account. Reads premium request counts, reset date and plan. Total timeout is 20 seconds. | 10 min |
| Meshy | `MESHY_API_KEY` environment variable, then `%USERPROFILE%/.claude.json` → `mcpServers.meshy.env.MESHY_API_KEY`. Calls `GET https://api.meshy.ai/openapi/v1/balance`; displays credits remaining, with a percentage if a monthly allowance is configured or returned by the API. | 10 min |
| Custom command | User-configured executable and arguments. Reads JSON from standard output with a 30-second timeout. | Configured interval (at least 1 min) |

**Unofficial: uses undocumented endpoints that may change.** Kotam is independent of the service providers. Measurement availability depends on their APIs and local tools.

## Install

Download `kotam.exe` and its SHA-256 checksum from the repository's Releases page. Run the executable. On Windows 11, open **Settings → Personalization → Taskbar → Other system tray icons** and enable Kotam's icons to keep them visible. You can also drag an icon out of the hidden-icons overflow.

To build from source, install Rust (stable, MSVC toolchain), Visual Studio Build Tools with the Desktop development with C++ workload, and Windows SDK.

```powershell
cargo build --release
./target/release/kotam.exe
```

## Privacy

There is no telemetry or account service. Usage data and history remain on your computer. Claude and Meshy credentials are used in memory for HTTPS requests to their respective endpoints; redirects are disabled. Copilot uses GitHub CLI authentication for github.com. Antigravity uses its own CLI authentication. Kotam opens credential files read-only and never writes tokens, API keys or HTTP error bodies to its logs or history. Custom commands execute locally with your permissions and may have their own network behavior.

Settings, quota-only history (up to seven days, with reads and pruning limited to the newest 16 MiB), notification state and logs are in `%APPDATA%/Kotam/`. The tray menu opens the settings file.

## Security

The settings file can execute commands through custom providers. Child processes inherit your user environment, except that `TOKEN`, `API_KEY`, `SECRET` and every variable whose name ends in `_TOKEN`, `_API_KEY`, `_SECRET`, `_ACCESS_KEY` or `_PRIVATE_KEY` are removed (case-insensitively) from custom commands, `agy` and `gh`. GitHub CLI also clears `GH_HOST` and receives a fresh `GH_TOKEN` only for an explicitly selected account. Add only commands you trust. HTTP requests to Claude and Meshy use direct TLS connections and do not inherit environment proxy settings.

The widget attaches as a child window of Explorer's taskbar (`Shell_TrayWnd`), sharing its input queue. File access, provider detection, network requests, process launches and UI Automation queries run on background workers to keep the main UI thread responsive. Set `gorev_cubugu = false` to disable this integration.

## Settings

`%APPDATA%/Kotam/ayarlar.toml` is created on first launch with all settings and English comments. Menu changes retain the documented settings and comments. Manual edits take effect at the next refresh. If a manual edit leaves the file unreadable while Kotam is running, the last valid settings stay in use and one warning is shown (a tray notification when notifications are on, otherwise at the top of the panel); the file is not moved or rewritten. At startup an unreadable file (or one larger than 1 MiB) is backed up as `ayarlar.toml.bozuk-*` (the newest five backups are kept) and defaults are written. The GUI supports Turkish and English. The settings keys retain their Turkish names.

| Key | Meaning |
| --- | --- |
| `dil` | `"otomatik"` (Windows UI language), `"tr"`, or `"en"`. |
| `aralik_dk` | Global refresh interval in minutes: 2, 5, 10 or 15 (default 5). Provider minimums also apply to manual refresh. |
| `gorev_cubugu` | Enable the embedded taskbar widget (default true). |
| `gorev_cubugu_havuzlar` | Pool keys shown in the widget. Default: up to three detected providers in order `claude`, `codex`, `antigravity`, `copilot`, `meshy`, then custom commands. An empty list automatically selects detected pools. |
| `tepside` | Separate tray icons (empty by default). Existing selections are preserved. |
| `bildirimler` | Enable quota notifications and tray balloons (default false). Set `true`, or tick "Quota notifications" in the tray menu, to enable. While off, no balloon is shown; app warnings (settings problems, widget fallback) appear at the top of the panel instead. |
| `windows_ile_baslat` | Start with Windows; managed via the tray menu. |
| `copilot_gh_kullanici` | Optional GitHub CLI account name. Empty uses the active account. |
| `codex_hesap` | Optional CodexBar snapshot account ID. Empty uses automatic selection. If set, unscoped session fallback is disabled. |
| `meshy_aylik_kredi` | Positive monthly credit allowance. Default 0 uses the API monthly allowance when available, otherwise shows remaining credits only. |
| `[[ozel]]` | Custom providers (none by default). |

### Custom commands

Each command uses `ad` (pool name), `komut` (executable followed by separate arguments), and `aralik_dk` (minimum interval). Use an absolute EXE path or an EXE on PATH. Output must be UTF-8 JSON:

```json
{"plan":"Example","windows":[{"name":"Session","used_percent":25,"resets_at":"2026-12-24T01:00:00Z","length_minutes":300}],"warnings":[]}
```

The timestamp is ISO 8601 with timezone. A missing percentage is unknown; missing duration or reset time hides the pacing marker. A multi-pool object such as `{"claude": {...}, "codex": {...}}` also works. Colliding or reserved command names receive an `ozel:` prefix and a numeric suffix if needed. Multi-pool command outputs use a command-specific namespace. Up to 20 custom pools are shown. Command names and individual multi-pool keys are limited to 80 characters.

To opt in to an existing `limit.py` script supporting `--json`, replace the default `ozel = []` line with:

```toml
[[ozel]]
ad = "Limit script"
komut = ["python.exe", "-I", "D:/tools/limit.py", "--json", "--color", "never"]
aralik_dk = 10
```

Only configure executables you trust. Keep command output limited to quota data and safe display text.

## Troubleshooting

If Copilot quota is missing, select the GitHub CLI account with `copilot_gh_kullanici`. For CLI request failures, check `gh auth status`.

Generate a diagnostic PNG with real readings from detected providers and the configured tray icons:

```powershell
./kotam.exe --canli-png ./diagnostic/panel.png --dil en
```

The optional `--dil tr|en` overrides the configured language. The command uses the normal provider authentication and requests once, saves the panel and `simge-<pool>-32.png` files alongside it, and exits without updating history or notification state. The images contain live quota information.

## Contribute

See [CONTRIBUTING.md](CONTRIBUTING.md) for development and provider tests. Licensed under [MIT](LICENSE).
