---
title: Packages
description: What each Creeba package does, where it runs, and what it gives you.
---

Take only what you need. The core is enough to exchange messages. The others add to it.

| Package | What it does | Where it runs |
| --- | --- | --- |
| [`creeba-core`](#creeba-core) | Sends, receives, follows who is present | Everywhere |
| [`creeba-iroh-mdns`](#creeba-iroh-mdns) | Links devices over the local network or the internet | Bun, Node |
| [`creeba-ws`](#creeba-ws) | Links devices through your server | Everywhere |
| [`creeba-oplog`](#creeba-oplog) | Keeps the journal and settles conflicts | Everywhere |
| [`creeba-oplog-prisma`](#creeba-oplog-prisma) | Connects the journal to Prisma | Bun, Node |
| [`creeba-mesh`](#creeba-mesh) | Checks cards and shares the journal between members | Everywhere |
| [`creeba-expo`](#creeba-expo) | Links phones over the local network | iOS, Android |

All names start with `@streamline-pulse/`. The packages on npm carry the same version number: update them together. The list of changes is on [GitHub](https://github.com/streamline-pulse/creeba/releases).

For Rust, see the [Rust guide](/guides/rust/).

## creeba-core

| Name | Role |
| --- | --- |
| `CreebaSync` | A session: `start`, `send`, `broadcast`, `peers`, `setIdentity`, `on`, `destroy` |
| `CompositeTransport` | Several transports in one |
| `MemoryNetwork`, `MemoryTransport` | A network inside a program, for tests |
| `encodeFrame`, `decodeFrame` | Turn a message into bytes and back |
| `SyncTransport` | What a transport must provide |

Guide: [Send and receive](/guides/core/).

## creeba-iroh-mdns

| Name | Role |
| --- | --- |
| `IrohMdnsTransport` | The transport |
| `generateSecretKey`, `publicKeyOf` | Create the key of a device, find its identifier |
| `sign`, `verify` | Sign a message, check a signature |

Guide: [Transports](/guides/transport/).

## creeba-ws

| Name | Role |
| --- | --- |
| `WsClientTransport` | On the device: opens the link and opens it again if it drops |
| `WsServerTransport` | On the server: `attach` receives each connection |

Guide: [Through your server](/guides/transport/#through-your-server).

## creeba-oplog

| Name | Role |
| --- | --- |
| `OpLog` | The journal: `init`, `record`, `applyRemote` |
| `OpStore`, `Projection` | What you write to use your own database |
| `MemoryOpStore`, `MemoryProjection` | The same, in memory |
| `replay` | Rebuilds the data from the journal |
| `compact` | Separates the useful lines from the others |

Guide: [The journal](/guides/oplog/).

## creeba-oplog-prisma

| Name | Role |
| --- | --- |
| `createOpLog` | Returns `client`, `oplog`, `store`, `projection`, `ready` and `onLocalOp` |
| `PrismaOpStore`, `PrismaProjection` | The two pieces, on their own |

Guide: [With Prisma](/guides/prisma/).

## creeba-mesh

| Name | Role |
| --- | --- |
| `MeshSync` | Admits members, shares the journal, catches up |
| `signMembership`, `verifyMembership` | Sign a card, check it |
| `randomCertId` | Gives a card a number, so you can withdraw it |
| `encodeInvite`, `decodeInvite`, `confirmationCode` | Invite a new device |
| `encryptSecret`, `decryptSecret`, `newSecretKey` | Hide a value in the journal |
| `nobleCrypto` | Keys and signatures, everywhere |

Guides: [Who may come in](/guides/mesh/) and [Add a device](/guides/pairing/).

## creeba-expo

| Name | Role |
| --- | --- |
| `IrohExpoTransport` | The transport for iOS and Android |

It is not on npm yet. Guide: [Expo](/guides/expo/).
