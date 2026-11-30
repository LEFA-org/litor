# Litor against a real LEFA

`apps/desktop/tests/lefa_e2e.rs` runs Litor's LEFA work end to end against
a real server, with the same machines the app uses (`SyncRun`, `PublishRun`,
`keep_both`). The mock-server tests prove the client keeps the contract;
this one proves the server and the client agree. It is `#[ignore]`d, so
`cargo tw` and CI never run it.

What it does, as the token's account: makes a project named
`E2E Litor <date time>` → first sync (private) → publish → a comment pinned
to a part (written as a second account) → read feedback → reply → resolve →
second sync (the public version stays) → a stale base comes back 409 →
keep both → forced upload → publish it → a photo → the instructions PDF →
a Wanted list → the source downloaded back unchanged.

LEFA has no route to delete a project, so each run leaves one project, named
as above and owned by the token's account, with its comment, photo, PDF and
Wanted list. Use a development LEFA, not a shared one.

## 1. A local LEFA

In the LEFA repository (`../lefa`), as its README says:

```sh
cp .env.example .env && pnpm install
(cd ../litor && cargo build --release -p litor_pack)   # the converter LEFA runs
pnpm db:start && pnpm db:migrate                       # Postgres on 127.0.0.1:54329
pnpm dev                                               # web :3000, API :3100, worker
pnpm db:seed                                           # demo accounts, password lefa-demo-1
```

Stop it afterwards with Ctrl+C on `pnpm dev`, then `pnpm db:stop`.

## 2. A token

In the browser: sign in as `mira@lefa.local` (password `lefa-demo-1`), open
Settings > Connections, make a token, and copy it (`lefa_…`).

Or from a shell, through the same web actions the page uses:

```sh
LEFA=http://localhost:3000
SESSION=$(curl -si -X POST $LEFA/api/rpc/auth/login -H 'x-lefa-rpc: 1' \
  -F '__args={"json":[null,{"__form":0}]}' \
  -F '__0:email=mira@lefa.local' -F '__0:password=lefa-demo-1' \
  | sed -n 's/^set-cookie: \(lefa_session=[^;]*\).*/\1/p')
curl -s -X POST $LEFA/api/rpc/settings/newToken -H 'x-lefa-rpc: 1' -H "Cookie: $SESSION" \
  -F '__args={"json":[null,{"__form":0}]}' -F '__0:name=Litor E2E'
# → {"json":{"data":{"ok":true,"token":"lefa_…"}}}
```

When done, revoke it: `curl -X DELETE $LEFA/api/litor/v1/token -H "Authorization: Bearer lefa_…"`.

## 3. Run it

```sh
LEFA_E2E_URL=http://localhost:3000 \
LEFA_E2E_TOKEN=lefa_… \
LEFA_E2E_COMMENTER=samples@lefa.local:lefa-demo-1 \
  cargo test -p litor-desktop --test lefa_e2e -- --ignored --nocapture
```

`LEFA_E2E_COMMENTER` (email:password of a second account) writes the pinned
comment; the Litor API has no route to write one. Without it the comment,
reply and resolve are skipped, and the test says so. It signs that account
in and out again; nothing else of it is kept.

Each step prints one `e2e · …` line; the last is the project's page. A run
on a development machine takes a few seconds, most of it the three
conversions.

The server must be `https`, or `http` on this computer: Litor sends no token
to plain `http` anywhere else.

## The round trip, with a browser (`lefa_roundtrip.rs`)

`apps/desktop/tests/lefa_roundtrip.rs` covers what `lefa_e2e.rs` leaves to a
person: signing in through the browser (the app's `SignIn`, the connect page,
PKCE), the web showing the published model in 3D, the downloaded source
opening with every `PartInstanceId` (past 2^53 and 2^63), step and the
allocator intact and LEFA's `parts.json` carrying the same ids, pins written
on the web read in Litor by part, a reply and a resolve showing on the web,
a moved and a deleted part making their pins need review after a republish
(as the pin impact said beforehand) and one re-attached from Litor, and a
photo-only project getting a model with its photos and comment kept.

It prints `@open <url>` and `@web <id> …` lines for the browser half and,
with `LEFA_RT_ACK_DIR`, waits for each answer. The LEFA repository runs the
whole thing against an isolated LEFA it starts and seeds itself, answering in
a real browser:

```sh
# in ../lefa, with this checkout as LITOR_DIR (its litor-pack is used too)
LITOR_DIR=../litor pnpm litor:roundtrip
```
