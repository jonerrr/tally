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

Tally uses the same Xtream credentials to download the guide from `xmltv.php` under your base URL. Set `EPG_URL` only if you want to use a different guide.

### Refresh and server settings

The server imports at startup and then refreshes every six hours by default. The channel catalog can update when the XMLTV provider is unavailable. The server keeps the last good guide during a failed guide import or refresh. With neither catalog source configured, it serves the data already on disk. Keep the data directory private because it contains upstream stream URLs with embedded credentials.

| Optional variable                | Default               | Purpose                                                          |
| -------------------------------- | --------------------- | ---------------------------------------------------------------- |
| `XTREAM_OUTPUT`                  | Automatic             | Set to `ts` or `m3u8`. Automatic mode prefers MPEG-TS.           |
| `EPG_URL`                        | Unset                 | Override the Xtream guide or supply a guide for an M3U playlist. |
| `REFRESH_INTERVAL_MINUTES`       | `360`                 | Minutes between import attempts.                                 |
| `GUIDE_REFRESH_INTERVAL_MINUTES` | Catalog interval      | Set a separate XMLTV refresh interval in minutes.                |
| `DATA_DIR`                       | `data`                | SQLite catalog, guide files, and published lineup.               |
| `BIND_ADDR`                      | `127.0.0.1:5004`      | Tuner listen address.                                            |
| `TUNER_URL`                      | Local loopback origin | Origin advertised to Plex for tuner and playback requests.       |
| `IMAGE_URL`                      | Tuner origin          | Origin for channel logo URLs.                                    |
| `WEB_BIND_ADDR`                  | Unset                 | Private address for the editor listener.                         |
| `ADMIN_DIR`                      | `frontend/build`      | Directory containing the built editor.                           |
| `TUNER_COUNT`                    | `1`                   | Advertised tuner count and concurrent playback limit.            |
| `FFMPEG`                         | `ffmpeg`              | FFmpeg executable. Install `ffprobe` alongside it.               |

## Run locally

With your source variables exported, build the editor and start the server.

```bash
pnpm --dir frontend install --frozen-lockfile
pnpm --dir frontend build
WEB_BIND_ADDR=127.0.0.1:8080 cargo run
```

Open `http://127.0.0.1:8080/` to use the editor served by Rust.

The local backend task reads the three Xtream settings from fnox. For frontend development, start `mise run dev:backend` in one terminal. Once the backend is listening, run `mise run dev:frontend` in another for live reload, or `mise run preview:frontend` for the built editor. Open the URL printed by Vite. Both modes proxy `/api` to port `8080`.

## Edit and publish

Add channels from the catalog on the left and configure their numbers, display names, Plex categories (`News`, `Sports`, `Movie`, `Series`, `Kids`), and guide matches in your lineup on the right. Guide matching uses the provider's XMLTV ID when available, then a unique exact name. Select **Save** to keep draft edits, or **Publish** to review the changes going to Plex and make them live. Each playback test uses one tuner slot while it checks transport startup and audio compatibility.

Newly added channels get a category suggestion when the provider group or channel name indicates one clearly. You can change or clear it. Use the checkboxes in the catalog to add several channels at once, or in your lineup to update categories, remove channels, or restore removals together.

Leave **Display name** blank to use the full provider name. After a catalog refresh, publish any name changes you want Plex to receive. Guide refreshes update program listings independently.

Publishing an empty draft clears an existing tuner lineup. If another editor changes the draft or published lineup during review, reload the editor and review again. A playback test reports unverified audio when FFprobe cannot inspect the stream.

Publishing updates the live tuner lineup and filtered XMLTV guide atomically, injecting the selected `<category>` tag into program listings when missing. The Xtream API uses provider stream IDs to preserve channel selections across refreshes. Guide refreshes update program listings using the published channel numbers, categories, and guide mappings. A failed guide refresh leaves the previous guide available.

### Event pools

Select a group and change **Publish group as** to **Event pool**. Set the starting number and the number of virtual channels. For example, a pool named Hockey with two slots starting at 900 publishes Hockey 1 and Hockey 2 on 900 and 901 regardless of how many sources you add.

1. Add event feeds to the group and check their XMLTV mappings. If multiple sources share a guide ID, the first source wins.
2. Under **Title filter**, choose **Include only matching** to keep titles matching any rule, or **Exclude matching** (the default) to drop them. Select **Find titles** to pick from up to 12 common titles. Under **Advanced rules**, enter one case-insensitive regular expression per line. For example, include `^NFL Football` for games on regional stations, or exclude `^No Event Today$` for idle feeds. Blank rules keep all listings in either mode. Select **Refresh counts** after editing rules. Counts cover listings before merging and slot assignment.
3. Enable **Merge duplicate events across sources** to use the first available source in group order for each exact XMLTV title, start time, and stop time. If the first source is busy, the next free source can carry the event. Merging is off by default. The schedule always removes duplicates within a single source.
4. Select **Preview schedule** to inspect live, upcoming, and skipped events in your local timezone. Earlier starts take priority, with source order within the group breaking ties. Skipped events show whether the pool is full or another listing is using the same source. More slots only help when the pool is full.
5. Select **Publish** to review lineup changes. Expand a pool to check its schedule. If the guide changes during review, review the new schedule before publishing.

Tally uses the first nonempty XMLTV title and requires valid start and stop times. Listings without an offset use UTC. Missing listings leave a slot idle. Tally never reads game times from provider channel names or probes streams to decide which events to schedule.

Guide refreshes rebuild the schedule using published settings. Previews, publications, and refreshes keep an event on its previous slot when available. Renumbering a pool preserves its stream URLs. The virtual channels stay visible in Plex even when idle. Tuning an idle slot returns HTTP 503. Each tune opens the source scheduled at that instant. An open stream stays on its original source, so tune again for the next event. Plex fetches guide changes separately.

If any source in a pool has a logo, the XMLTV guide gives each virtual channel a stable image URL. Each request returns the live source’s logo or, while idle, the next scheduled source’s logo. If there is no event or the selected source has no logo, the URL returns 404. Tally sends `Cache-Control: no-store` for virtual logos. Clients decide when to request the image again.

This release uses database schema 8 and a new publication format. Start with a fresh `DATA_DIR` and recreate the lineup. There is no migration.

## Connect Plex

Add the tuner using its reachable origin on port `5004` and point Plex to `/guide.xml` at the same origin. For a remote Plex instance, set `BIND_ADDR` to an address Plex can reach and `TUNER_URL` to the origin Plex should use. Refresh the guide or rescan channels from Plex when needed.

```bash
curl -fsS http://127.0.0.1:5004/discover.json
curl -fsS http://127.0.0.1:5004/lineup.json
curl -fsS http://127.0.0.1:5004/guide.xml
```

Set `IMAGE_URL` to the external HTTPS origin if Plex clients fetch channel logos through a reverse proxy. Allow `GET` and `HEAD` requests to `/images/channels/` on the tuner. Keep the editor listener private and put it behind authentication when exposing it through a reverse proxy.

The logo proxy fetches HTTP(S) logos from public IP addresses only, blocking loopback, private, link-local, and other non-public addresses (including across redirects).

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
