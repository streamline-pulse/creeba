<img src="./docs/public/logo.svg" width="72" alt="">

# Creeba

[![CI](https://github.com/streamline-pulse/creeba/actions/workflows/ci.yml/badge.svg)](https://github.com/streamline-pulse/creeba/actions/workflows/ci.yml)
[![npm](https://img.shields.io/npm/v/@streamline-pulse/creeba-core?label=npm)](https://www.npmjs.com/package/@streamline-pulse/creeba-core)
[![crates.io](https://img.shields.io/crates/v/creeba-core?label=crates.io)](https://crates.io/crates/creeba-core)
[![license](https://img.shields.io/npm/l/@streamline-pulse/creeba-core)](./LICENSE)

Each device keeps its own data and swaps its changes directly with the others. When the
network is cut, everyone goes on working; when it comes back, all devices reach the same
result. For TypeScript and Rust.

**[Try it and read the guides on creeba.com](https://creeba.com)** ([en français](https://creeba.com/fr/))

## Start

```bash
bun add @streamline-pulse/creeba-core @streamline-pulse/creeba-iroh-mdns
```

```ts
import { CreebaSync } from "@streamline-pulse/creeba-core";
import { IrohMdnsTransport } from "@streamline-pulse/creeba-iroh-mdns";

interface Change { product: string; quantity: number }

const sync = new CreebaSync<Change>({
  transport: new IrohMdnsTransport<Change>(),
  identity: { userId: "till" },
  topic: "my-shop",
});

sync.on("data", (change, from) => console.log(from?.userId, change));
sync.on("peer", () => sync.broadcast({ product: "rice", quantity: 11 }));

await sync.start();
```

Run it on two computers of the same network: they find each other and exchange the change.

## Packages

Take only what you need: a browser or a phone never loads the native code of iroh, and the
core never loads Prisma.

| Package | What it does | Where it runs |
|---|---|---|
| [`creeba-core`](./packages/core) | Sends, receives, follows who is present | Everywhere |
| [`creeba-iroh-mdns`](./packages/iroh-mdns) | Links devices over the local network or the internet, encrypted | Bun, Node |
| [`creeba-ws`](./packages/ws) | Links devices through your server | Everywhere |
| [`creeba-oplog`](./packages/oplog) | Keeps the journal of changes and settles conflicts | Everywhere |
| [`creeba-oplog-prisma`](./packages/oplog-prisma) | Connects the journal to Prisma | Bun, Node |
| [`creeba-mesh`](./packages/mesh) | Checks who may come in, offline, and shares the journal between members | Everywhere |
| [`creeba-expo`](./packages/expo) | Links phones over the local network (not on npm yet) | iOS, Android |

All names start with `@streamline-pulse/`.

## Guides

- [First steps](https://creeba.com/getting-started/)
- [Send and receive](https://creeba.com/guides/core/), and catch up on missed messages
- [The journal](https://creeba.com/guides/oplog/): how conflicts are settled
- [With Prisma](https://creeba.com/guides/prisma/): the journal fills itself
- [Who may come in](https://creeba.com/guides/mesh/) and [Add a device](https://creeba.com/guides/pairing/)
- [Transports](https://creeba.com/guides/transport/): local network, internet, your server, your own
- [Expo](https://creeba.com/guides/expo/) and [Rust](https://creeba.com/guides/rust/)

Complete apps are in [`examples/`](./examples).

## Rust crates

Creeba also exists in Rust, under [`rust/`](./rust), speaking the same
wire format: `creeba-core` (codec, presence, memory and composite transports),
`creeba-oplog` (hybrid logical clock, field-level LWW, compaction), `creeba-mesh` (node
identity, membership certificates, org scoping, catch-up and gossip) and `creeba-iroh`
(the iroh + mDNS transport, interoperable with `creeba-iroh-mdns`: same ALPN, framing and
mDNS record; checked live by `bun rust/interop/iroh-interop.ts`). All are checked
against the golden vectors of [`rust/interop/vectors.json`](./rust/interop/vectors.json),
produced by the TypeScript packages (`bun rust/interop/vectors.ts`); a TypeScript test
fails if the packages drift from them.

## Monorepo, build & publish

This is a Bun-workspace monorepo (`packages/*` + `examples/*`) with a shared
dependency **catalog** and coordinated versioning via
[changesets](https://github.com/changesets/changesets). Internal deps use the
`workspace:*` protocol (rewritten to the concrete version at publish).

Each package builds to `dist/` (ESM `.js` + `.d.ts` + source maps) via `tsc`
(`rewriteRelativeImportExtensions` keeps `.ts` specifiers in source and emits
`.js`; `scripts/fix-dts.mjs` aligns the declaration files). `publishConfig.access`
is `public` on every package.

```bash
bun install            # one install links the whole workspace
bun run build          # builds all publishable packages (topological order)

# record a version bump, then let CI open a release PR + publish on merge:
bun run changeset
```

Publishing is automated by `.github/workflows/release.yml` (changesets action):
on merge to `main` it runs `bun run version-packages` then `bun run release`
(`scripts/release.mjs` publishes only what isn't already on the registry, deps
first). A manual publish is `bun run release` after `bun run build`.

## Dev & test

```bash
# 2-node P2P test (mDNS discovery + iroh exchange), from the electrobun example:
cd examples/creeba-chat-electrobun
CREEBA_DEBUG=1 bun scripts/p2p-smoke.ts
```

## License

MIT © Streamline Pulse
