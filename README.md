# Tally

Tally imports live channels from an M3U playlist or the Xtream API and matches them to XMLTV listings. Use the browser editor to curate a lineup and publish it to Plex through an HDHomeRun-style tuner.

## Configuration

Configure one catalog source per server. If your provider supports the Xtream API, prefer it over M3U: Tally fetches only live channels (skipping VOD and series playlists), downloads smaller JSON payloads, automatically picks an allowed output format (`ts` or `m3u8`), and tracks channels by stable provider stream IDs that survive host or credential changes. Use M3U for non-Xtream or pre-filtered playlists.

### M3U playlist

Set `M3U_URL` to the provider’s HTTP(S) channel playlist. Set `EPG_URL` to its XMLTV guide for listings, or omit it for a channels-only import.

For an Xtream-compatible provider, request **`type=m3u_plus&output=ts`**.

```bash
export M3U_URL='https://provider.example/get.php?username=USER&password=PASS&type=m3u_plus&output=ts'
export EPG_URL='https://provider.example/xmltv.php?username=USER&password=PASS'
```

- `type=m3u_plus` requests the XMLTV IDs, channel groups, and logos the editor uses. Basic `type=m3u` playlists also work, but the provider may omit those fields.
- `output=ts` requests MPEG-TS streams, which Tally can read directly. If your provider works better with HLS, use `type=m3u_plus&output=m3u8`. Tally uses FFmpeg to remux HLS for Plex.

Tally resolves relative links against the downloaded playlist and skips standard Xtream movie and series URLs. A playlist can supply a unique `channel-id` attribute per channel or stream variant. Otherwise, Tally identifies the channel by its stream URL after dropping the fragment and the `token`, `access_token`, `auth`, `expires`, and `signature` query parameters. Streams that differ only in those URL fields need separate `channel-id` values. The full URL is used for playback.

### Xtream API

To use the Xtream API, leave `M3U_URL` unset and set these three variables together.

| Variable          | Value                                           |
| ----------------- | ----------------------------------------------- |
| `XTREAM_BASE_URL` | Provider URL, including any port or path prefix |
| `XTREAM_USERNAME` | Provider username                               |
| `XTREAM_PASSWORD` | Provider password                               |

Set `EPG_URL` to the XMLTV endpoint with your provider credentials to import listings. For Xtream providers this is typically `https://provider.example/xmltv.php?username=USER&password=PASS`.

### Refresh and server settings

The server imports at startup and then refreshes every six hours by default. The channel catalog can update when the XMLTV provider is unavailable. The server keeps the last good guide during a failed guide import or refresh. With neither catalog source configured, it serves the data already on disk. Keep the data directory private because it contains upstream stream URLs with embedded credentials.

| Optional variable                | Default               | Purpose                                                                              |
| -------------------------------- | --------------------- | ------------------------------------------------------------------------------------ |
| `XTREAM_OUTPUT`                  | Automatic             | Set to `ts` or `m3u8`. Automatic mode prefers MPEG-TS.                               |
| `EPG_URL`                        | Unset                 | XMLTV guide URL for either source. Omit for a channels-only import.                  |
| `REFRESH_INTERVAL_MINUTES`       | `360`                 | Minutes between import attempts.                                                     |
| `GUIDE_REFRESH_INTERVAL_MINUTES` | Catalog interval      | Set a separate XMLTV refresh interval in minutes.                                    |
| `DATA_DIR`                       | `data`                | SQLite catalog, guide files, and published lineup.                                   |
| `BIND_ADDR`                      | `127.0.0.1:5004`      | Tuner listen address.                                                                |
| `TUNER_URL`                      | Local loopback origin | Origin advertised to Plex for tuner and playback requests.                           |
| `IMAGE_URL`                      | Tuner origin          | Origin for channel logo URLs.                                                        |
| `LOGO_ORIGINS`                   | Unset                 | Comma-separated trusted HTTP(S) origins for logos hosted outside the catalog origin. |
| `WEB_BIND_ADDR`                  | Unset                 | Private address for the editor listener.                                             |
| `ADMIN_DIR`                      | `frontend/build`      | Directory containing the built editor.                                               |
| `TUNER_COUNT`                    | `2`                   | Advertised tuner count and concurrent playback limit.                                |
| `FFMPEG`                         | `ffmpeg`              | FFmpeg executable. Install `ffprobe` alongside it.                                   |

## Run locally

With your source variables exported, build the editor and start the server.

```bash
pnpm --dir frontend install --frozen-lockfile
pnpm --dir frontend build
WEB_BIND_ADDR=127.0.0.1:8080 cargo run
```

Open `http://127.0.0.1:8080/` to use the editor served by Rust.

The local backend task reads `M3U_URL` and `EPG_URL` from fnox. For frontend development, start `mise run dev:backend` in one terminal. Once the backend is listening, run `mise run dev:frontend` in another for live reload, or `mise run preview:frontend` for the built editor. Open the URL printed by Vite. Both modes proxy `/api` to port `8080`.

## Edit and publish

Add channels from the catalog on the left and configure their numbers, display names, Plex categories (`News`, `Sports`, `Movie`, `Series`, `Kids`), and guide matches in your lineup on the right. Guide matching uses the provider's XMLTV ID when available, then a unique exact name. Select **Save** to keep draft edits, or **Publish** to review the changes going to Plex and make them live. Each playback test uses one tuner slot while it checks transport startup and audio compatibility.

Newly added channels get a category suggestion when the provider group or channel name indicates one clearly. You can change or clear it. Use the checkboxes in the catalog to add several channels at once, or in your lineup to update categories, mark event slots, remove channels, or restore removals together.

Mark a channel as an **Event slot** when its listings change with individual games. The editor shows the current or next XMLTV event, and a matched slot can remain in the published guide between games. Catalog announcements appear in the editor when available. Event exports omit expired listings and known provider status messages.

Publishing an empty draft clears an existing tuner lineup. If another editor changes the draft or published lineup during review, reload the editor and review again. A playback test reports unverified audio when FFprobe cannot inspect the stream.

Publishing updates the live tuner lineup and filtered XMLTV guide atomically, injecting the selected `<category>` tag into program listings when missing. The Xtream API uses provider stream IDs to preserve channel selections across refreshes. Guide refreshes update program listings using the published channel numbers, categories, and guide mappings. A failed guide refresh leaves the previous guide available.

## Connect Plex

Add the tuner using its reachable origin on port `5004` and point Plex to `/guide.xml` at the same origin. For a remote Plex instance, set `BIND_ADDR` to an address Plex can reach and `TUNER_URL` to the origin Plex should use. Refresh the guide or rescan channels from Plex when needed.

```bash
curl -fsS http://127.0.0.1:5004/discover.json
curl -fsS http://127.0.0.1:5004/lineup.json
curl -fsS http://127.0.0.1:5004/guide.xml
```

Set `IMAGE_URL` to the external HTTPS origin if Plex clients fetch channel logos through a reverse proxy. Allow `GET` and `HEAD` requests to `/images/channels/` on the tuner. Keep the editor listener private and put it behind authentication when exposing it through a reverse proxy.

The logo proxy fetches images from the catalog’s origin and any origins configured in `LOGO_ORIGINS`. For M3U, the catalog origin is the origin that serves the playlist after redirects. Add the origins of any other trusted logo CDNs, including redirects from the image URLs themselves.

The built editor only loads images from its own origin. Proxied logos are served with a sandbox policy for direct browser visits.

## Run with Podman

Pass your source variables through to the container. For an M3U playlist with guide listings, run the following commands.

```bash
podman build -t localhost/tally:test .
podman run --rm --name tally-test \
  -p 127.0.0.1:5004:5004 \
  -p 127.0.0.1:8080:8080 \
  -e M3U_URL -e EPG_URL \
  -e WEB_BIND_ADDR=0.0.0.0:8080 \
  -v tally-test:/data localhost/tally:test
```
