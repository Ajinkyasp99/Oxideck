# OxiDeck message format

The phone and tablet talk to the hub on the laptop over encrypted WebSocket connections. Every text message is a JSON object with a `type`. Binary messages carry video or file content. The exact fields are in `hub/src/protocol.rs`.

- **Address:** `wss://<laptop>:47810`. The port is set in `~/.config/oxideck/hub.json`.
- **Finding the laptop:** the hub announces `_oxideck._tcp` on the network, with its id in the `hub` field.
- **Size limit:** 256 KiB per message from a device. A larger one closes that connection.
- **Who can connect:** only this laptop and devices on the same Wi-Fi or cable network. VPN and Docker networks are refused.
- **Web pages are refused:** a connection with an `Origin` header gets a 403.
- **Errors:** `{"type": "error", "message": "..."}`. The main connection stays open after one.

## Pairing and login

The hub's id is the SHA-256 of its certificate. A device only accepts that certificate.

The laptop shows a link as a QR code. Its code works once, for 120 seconds:
```
oxideck://pair?host=192.168.1.5&port=47810&hub=<hub id>&code=<code>
```

Login must finish within 10 seconds:
1. The hub sends `hello` with `hub_id` and a random `nonce`.
2. The device signs the text `oxideck-login-v1:<hub_id>:<nonce>` with its own P-256 key. The key never leaves the device; the hub only stores the public part.
3. The device sends one of these:
   - `pair` with `code`, `name`, `kind` (`phone` or `tablet`), `public_key` and `signature`
   - `auth` with `device_id` and `signature`
4. The hub answers `welcome` with `device_id` and `laptop`, or `denied` with a `reason` (`bad_code`, `unknown_device` or `bad_signature`) and closes.

Removing a device on the laptop closes all its connections at once.

## Main connection

| Device sends | Hub answers |
|---|---|
| `get_status` | `status` with `name`, `hub_version` and `battery` (missing without one) |
| `list_files` with `path` | `files` |
| `follow` | `tasks`, `sessions` and `shelf`, now and after every change, in any order |
| `decide` with `approval` and `allow` | `done` |
| `shelf_add_text` with `text` | `done`. The text is also on the laptop's clipboard then |
| `shelf_delete` with `id` | `done` |
| `shelf_clear` | `done` |
| `shelf_to_session` with `id`, `session` and `message` | `done` |

Paths are relative to the home folder. Hidden files and anything outside the home folder are refused.

These turn the connection into one with a single job, so each needs its own connection: `start_screen`, `download`, `upload`, `open_session`, `open_oxishell`, `open_pane`, `shelf_add` and `shelf_get`.

## Screen

1. The device sends `start_screen` with `quality` (`low`, `medium` or `high`) and optionally `monitor`, the name of the monitor to show. Without it, or with `null`, the picture has all of them.
2. The hub sends `screen_started` with `width` and `height`, `monitor` (the one in the picture, or `null` for all) and `monitors`, a list with the `name` of each from left to right. It sends this again whenever any of it changes. If the chosen monitor is unplugged, the picture has all of them again.
3. Every binary message is one H.264 frame: one byte that is 1 for a key frame, then the data.
4. The device answers every frame with `shown`. The hub sends at most 3 frames ahead and skips the rest, so a slow network causes fewer frames instead of delay.
5. `screen_ended` has a `reason`: `disconnected_on_laptop` or `capture_failed`.
6. After every left click, `text_field` says with `focused` whether something that can be typed into has the keyboard now. It is not sent if the laptop doesn't use IBus.

While nothing on the screen changes, the hub sends only about one frame per second.

The device can also send `set_quality`, `set_monitor` with `monitor` (a name or `null`), and input:

| Message | Meaning |
|---|---|
| `move_to` with `x`, `y` | Pointer position in the picture, from 0 to 1 |
| `button` with `button`, `down` | `left`, `middle` or `right` |
| `scroll` with `x`, `y` | Wheel steps, positive is right and down |
| `text` with `text` | Types it as it is |
| `keys` with `keys` | Pressed together, such as `["ctrl", "c"]` |

## Files

**To the device:** `download` with `path`, or `shelf_get` with `id`. The hub sends `download_started` with `name` and `size`, the content in binary messages, then `download_finished` with `sha256`.

**To the laptop:** `upload` with `folder`, `name`, `size` and `replace`, or `shelf_add` with `name` and `size`. The hub answers `upload_ready`, or `file_exists` if `replace` is false and the name is taken. After the content it sends `uploaded` with `path` and `sha256`, or `shelf_added` with `id` and `sha256`.

A copy that is cut off leaves nothing behind.

## Agent tasks

The tasks come from hooks that Claude Code and Codex run (`deck hook claude` and `deck hook codex`). A task has an `id`, `agent`, `folder`, `title`, `detail`, `updated` and one of these states: `running`, `waiting`, `done`, `failed` or `stopped`. The newest 30 are kept for 24 hours, in memory only.

A request in `approvals` has an `id`, `tool`, `folder` and the full `request`. Invisible characters in it are shown as codes such as `\u{202e}`. Requests over 20,000 characters can only be answered on the laptop.

**No answer never means Allow:** if the hub stops, the device is gone or the time runs out, the agent asks on the laptop.
- **Claude Code** asks on the laptop at the same time, and the first answer counts.
- **Codex** shows nothing while its hook runs. So it only waits for a device when one is connected and nobody has used the laptop for a minute, and it asks on the laptop as soon as someone does.

## Agent sessions

`deck claude` and `deck codex` start the agent in a terminal that the hub can read and type into. A task that runs in one has its `session` id. A task that runs in an OxiShell terminal has its `pane` id.

After `open_session` with `id`, the hub sends `session_text` with the recent output after every change, and `session_ended` when the agent stops. The device can send:
- `reply` with `text`, which types it and presses Enter
- `press` with `key`: `enter`, `escape`, `tab`, `backtab`, `interrupt`, `up` or `down`

## OxiShell

The hub asks OxiShell through its own socket, and only while a device looks at it.

After `open_oxishell`, the hub sends `oxishell` now and after every change:

- `running`: false if OxiShell isn't open.
- `projects`: each has `id`, `name`, `unread`, an optional `branch` and `tabs`. A tab has `id`, `name` and `panes`, which are its terminals. A pane has `id`, `title`, `ports`, an optional `agent` and an optional `state` (`running`, `waiting` or `idle`).

The device can send `new_tab` with the `project` id. The answer is `tab_opened` with the new `pane` id, or `error`.

After `open_pane` with `id`, the hub sends `pane_opened` with `can_type`, which is false while OxiShell's settings don't let other programs type. From then on it works like an agent session. If typing fails, the hub sends `error` with a `message`.

## Shelf

The last 50 items, at most 100 MB each, are plain files in `~/.local/share/oxideck/shelf`. A name is `<time in ms>~<device>~<name>`, which is also the item's `id`. An item has a `kind` (`text`, `image` or `file`), `name`, `from`, `size` and `time`; a text also has its first 2,000 characters in `text`.

Texts and pictures copied on the laptop are added by themselves, except these:
- anything a password manager marks as a password
- copied files
- what the window of "Show phone" syncs from the phone's clipboard, because it doesn't say what is a password

`shelf_to_session` types the item's path and the message into an agent's terminal, so it can open a picture.

## Commands on the laptop

`oxideck-hub` and `deck` talk to the running hub over `$XDG_RUNTIME_DIR/oxideck.sock`, which only this user can open. It takes one JSON request per line and gives one JSON answer per line; see `Request` and `Answer` in `hub/src/local.rs`.
