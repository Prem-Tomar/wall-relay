# WallRelay local commands, version 1

The running desktop app owns validation, wallpaper playback, and display recovery. The transport uses files in the current user's WallRelay settings directory. It has no TCP listener and starts no secondary service. Keep the directory private to the signed-in user. Another process with write access to this directory can issue commands.

Use `%LOCALAPPDATA%\WallRelay` on Windows or `~/Library/Application Support/WallRelay` on macOS. The session ID identifies one running app instance. A stopped app or missing session should yield a local `not_running` error in the client.

## Client lifecycle

1. Read `commands/session` as a decimal string. If the file is absent, report that WallRelay is unavailable. Never start a second instance implicitly.
2. In `commands/<session>/`, write UTF-8 JSON to `<nonce>.tmp` and close the file. Choose a fresh 32-character hexadecimal nonce for every request. Limit the payload to 16 KiB. Rename atomically to `<nonce>.request`. The app reads up to eight requests per 250 ms tick.
3. Read `<nonce>.response` when it appears. Verify the version, then check for an error before using the data. Remove the response after reading. On timeout, clean up only your own files. Do not replay a mutation automatically.
4. A new session directory is created on each launch. Discard old requests and preview IDs when the session changes. A client that disconnects during preview cannot keep a change. The desktop timer remains authoritative.

Every request needs a numeric `version` of 1 and an `expires` Unix timestamp in milliseconds. Replace the sample timestamps with the current time plus 5,000 ms. The maximum accepted lifetime is 10 seconds.

## Example requests

Each line is a separate request. Copy the exact target ID returned by discovery, including JSON escaping. The value `*` is valid only for all-slideshow operations. The first example below requests an unsupported version to test the error path.

```json
{"version":2,"expires":1797998400000,"action":"displays list"}
{"version":1,"expires":1797998400000,"action":"displays list"}
{"version":1,"expires":1797998400000,"action":"profiles list"}
{"version":1,"expires":1797998400000,"action":"profiles apply","name":"Work","dry_run":true}
{"version":1,"expires":1797998400000,"action":"displays set","target":"A","options":{"resolution":"1920x1080","refresh":"59.94","right-of":"B"}}
{"version":1,"expires":1797998400000,"action":"keep","name":"0123abcd"}
{"version":1,"expires":1797998400000,"action":"revert","name":"0123abcd"}
{"version":1,"expires":1797998400000,"action":"wallpaper pause","target":"*"}
{"version":1,"expires":1797998400000,"action":"wallpaper next","target":"A"}
```

`displays list` returns an array with `id`, `name`, `primary`, position, pixel dimensions, orientation and capabilities. Mode rates use integer millihertz. Zero means unknown or automatic. `profiles list` returns profile names. `identify` shows numbered overlays. Playback operations include `next`, `previous`, `pause` and `resume`. Repeating pause or resume preserves that state.

For `displays set`, all option values are strings. Options include `rotation` in degrees and `primary` set to `"true"`. Use absolute `x` and `y` coordinates or one relative key from `left-of`, `right-of`, `above` or `below`. On macOS the mode dimensions are logical and `pixels` gives the rendered width and height. If several modes match a request, choose the scaling in the desktop app.

Dry runs return the draft after mode and layout checks. The driver and wallpaper sources are checked as part of actual preview. On a real change, the app owns a 15-second deadline. A second preview is rejected until the first is resolved.

## Example responses

```json
{"version":1,"code":"version","error":"Unsupported protocol version."}
{"version":1,"message":"Work","data":["Work"]}
{"version":1,"message":"Done.","data":{"ok":true}}
{"version":1,"message":"Preview 0123abcd expires in 15 seconds. Run wallrelayctl keep 0123abcd or wallrelayctl revert 0123abcd.","data":{"preview":"0123abcd","seconds":15}}
{"version":1,"code":"stale_target","error":"Display is no longer attached."}
```

Use the structured fields for decisions. Human-readable messages can change. Other error codes include `malformed`, `too_large`, `expired`, `version`, `unsupported`, `invalid_options`, `not_running` and `rejected`. A missing session or timeout must be detected by the caller because a stopped app cannot reply.
