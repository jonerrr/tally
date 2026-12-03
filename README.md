# Tally

Tally imports live channels and XMLTV listings from an Xtream provider. Use the browser editor to curate a lineup and publish it to Plex through an HDHomeRun-style tuner.

## Configuration

Set these three environment variables together to import an Xtream catalog.

| Variable          | Value                                           |
| ----------------- | ----------------------------------------------- |
| `XTREAM_BASE_URL` | Provider URL, including any port or path prefix |
| `XTREAM_USERNAME` | Provider username                               |
| `XTREAM_PASSWORD` | Provider password                               |

The server imports at startup and then refreshes every six hours by default. The channel catalog can update when the XMLTV provider is unavailable. The server keeps the last good guide during a failed guide import or refresh. With all three credential variables unset, it serves the data already on disk. Keep the data directory private because it contains upstream stream URLs with embedded credentials.

| Optional variable          | Default                | Purpose                                                                             |
| -------------------------- | ---------------------- | ----------------------------------------------------------------------------------- |
| `XTREAM_OUTPUT`            | Automatic              | Set to `ts` or `m3u8`. Automatic mode prefers MPEG-TS.                              |
| `XTREAM_SKIP_XMLTV`        | `false`                | Set to `true` to import channels while keeping any existing guide.                  |
| `XMLTV_URL`                | Provider's `xmltv.php` | Override the upstream guide URL.                                                    |
| `REFRESH_INTERVAL_MINUTES` | `360`                  | Minutes between import attempts.                                                    |
| `GUIDE_REFRESH_INTERVAL_MINUTES` | Catalog interval | Set a separate XMLTV refresh interval in minutes.                                     |
| `DATA_DIR`                 | `data`                 | SQLite catalog, guide files, and published lineup.                                  |
| `BIND_ADDR`                | `127.0.0.1:5004`       | Tuner listen address.                                                               |
| `TUNER_URL`                | Local loopback origin  | Origin advertised to Plex for tuner and playback requests.                          |
| `IMAGE_URL`                | Tuner origin           | Origin for channel logo URLs.                                                       |
| `LOGO_ORIGINS`             | Unset                  | Comma-separated trusted HTTP(S) origins for logos hosted outside the Xtream origin. |
| `WEB_BIND_ADDR`            | Unset                  | Private address for the editor listener.                                            |
| `ADMIN_DIR`                | `frontend/build`       | Directory containing the built editor.                                              |
| `TUNER_COUNT`              | `2`                    | Advertised tuner count and concurrent playback limit.                               |
| `FFMPEG`                   | `ffmpeg`               | FFmpeg executable. Install `ffprobe` alongside it.                                  |

## Run locally

With the Xtream variables exported, build the editor and start the server.

```bash
pnpm --dir frontend install --frozen-lockfile
pnpm --dir frontend build
WEB_BIND_ADDR=127.0.0.1:8080 cargo run
```

Open `http://127.0.0.1:8080/` to use the editor served by Rust.

For frontend development, start `mise run dev:backend` in one terminal. Once the backend is listening, run `mise run dev:frontend` in another for live reload, or `mise run preview:frontend` for the built editor. Open the URL printed by Vite. Both modes proxy `/api` to port `8080`.

## Edit and publish

Add channels from the catalog on the left and configure their numbers, display names, Plex categories (`News`, `Sports`, `Movie`, `Series`, `Kids`), and guide matches in your lineup on the right. Guide matching uses the provider's XMLTV ID when available, then a unique exact name. Select **Save** to keep draft edits, or **Publish** to review the changes going to Plex and make them live. Each playback test uses one tuner slot while it checks transport startup and audio compatibility.

Newly added channels get a category suggestion when the provider group or channel name indicates one clearly. You can change or clear it. Use the checkboxes in the catalog to add several channels at once, or in your lineup to update categories, mark event slots, remove channels, or restore removals together.

Mark a channel as an **Event slot** when its listings change with individual games. The editor shows the current or next XMLTV event, and a matched slot can remain in the published guide between games. Catalog announcements appear in the editor when available. Event exports omit expired listings and known provider status messages.

Publishing an empty draft clears an existing tuner lineup. If another editor changes the draft or published lineup during review, reload the editor and review again. A playback test reports unverified audio when FFprobe cannot inspect the stream.

Publishing updates the live tuner lineup and filtered XMLTV guide atomically, injecting the selected `<category>` tag into program listings when missing. Catalog refreshes keep channel IDs stable via provider stream IDs. Guide refreshes update program listings using the published channel numbers, categories, and guide mappings. A failed guide refresh leaves the previous guide available.

## Connect Plex

Add the tuner using its reachable origin on port `5004` and point Plex to `/guide.xml` at the same origin. For a remote Plex instance, set `BIND_ADDR` to an address Plex can reach and `TUNER_URL` to the origin Plex should use. Refresh the guide or rescan channels from Plex when needed.

```bash
curl -fsS http://127.0.0.1:5004/discover.json
curl -fsS http://127.0.0.1:5004/lineup.json
curl -fsS http://127.0.0.1:5004/guide.xml
```

Set `IMAGE_URL` to the external HTTPS origin if Plex clients fetch channel logos through a reverse proxy. Allow `GET` and `HEAD` requests to `/images/channels/` on the tuner. Keep the editor listener private and put it behind authentication when exposing it through a reverse proxy.

The logo proxy fetches images from the Xtream origin and any origins configured in `LOGO_ORIGINS`. Add the origins of any trusted logo CDNs, including redirect destinations used by your provider.

The built editor only loads images from its own origin. Proxied logos are served with a sandbox policy for direct browser visits.

## Run with Podman

With the Xtream variables exported in your shell, pass them through to the container.

```bash
podman build -t localhost/tally:test .
podman run --rm --name tally-test \
  -p 127.0.0.1:5004:5004 \
  -p 127.0.0.1:8080:8080 \
  -e XTREAM_BASE_URL -e XTREAM_USERNAME -e XTREAM_PASSWORD \
  -e WEB_BIND_ADDR=0.0.0.0:8080 \
  -v tally-test:/data localhost/tally:test
```
