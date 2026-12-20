# UniClient Backend

The online services for UniClient: accounts, friends, chat, parties, cosmetics,
the wardrobe, world hosting and share links. It runs at
`https://api.uniclient.lunarlol.cc`.

Written in Rust (axum, sea-orm) with a PostgreSQL database and S3-compatible
storage (Cloudflare R2).

## Deploy on Render

1. In Render, choose **New → Blueprint** and pick this repository. `render.yaml`
   creates the web service and the database.
2. Fill in the values it asks for. They come from a Cloudflare R2 bucket
   (R2 → Create bucket, then **Manage API tokens** for the keys).
3. In Render, open the service → **Settings → Custom Domains** and add
   `api.uniclient.lunarlol.cc`. Render shows a CNAME target.
4. In Cloudflare DNS for `lunarlol.cc`, add a **CNAME** record: name `api.uniclient`,
   target the value Render showed, proxy **DNS only** (grey cloud) until Render
   has issued the certificate.
5. Open `https://api.uniclient.lunarlol.cc/scalar` to check it is running.

The free plan sleeps after 15 minutes without traffic and its database expires
after 30 days. Switch the service to **Starter** and the database to
**Basic** before players use it.

## Run locally

See [`CONTRIBUTING.md`](CONTRIBUTING.md). `scripts/start-dev-env.sh` starts a
local PostgreSQL and S3 server with example data.

## License

AGPL-3.0. See [`LICENSE`](LICENSE) and [`NOTICE.md`](NOTICE.md).
