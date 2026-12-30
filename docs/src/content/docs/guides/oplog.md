---
title: The journal
description: Write down each change, replay it everywhere, and let every device reach the same result.
---

The journal keeps each change as a dated line: which row, which fields, which device. Devices exchange these lines, and each one works out the same result, whatever order they arrive in.

```bash
bun add @streamline-pulse/creeba-oplog
```

If your app uses Prisma, go straight to [With Prisma](/guides/prisma/): everything on this page is already connected.

## Write and receive changes

The journal needs two things from you: a place to keep its lines (`OpStore`), and a way to write a change into your data (`Projection`). To begin, take the versions that live in memory:

```ts
import { MemoryOpStore, MemoryProjection, OpLog, type Op } from '@streamline-pulse/creeba-oplog'

const store = new MemoryOpStore()
const data = new MemoryProjection()

const oplog = new OpLog(store, deviceId, {
  newId: () => crypto.randomUUID(),
  now: () => Date.now(),
  onLocalOp: (op) => sync.broadcast(op),
})
await oplog.init()

async function save(id: string, fields: Record<string, unknown>) {
  await data.upsert('Products', id, fields)
  await oplog.record({ entity: 'Products', entityId: id, kind: 'upsert', fields })
}

sync.on('data', (op) => oplog.applyRemote(op, data))
```

`deviceId` must be different on each device and stay the same from one start to the next. `sync` is the session from [Send and receive](/guides/core/), opened with `CreebaSync<Op>`.

Record only the fields that changed. That is what lets two people change the same row without erasing each other.

## Catch up after a cut

The simplest way is to give your lines to each device that comes in:

```ts
sync.on('peer', async (peer) => {
  for (const op of await store.list()) sync.send(peer.peerId, op)
})
```

A line already known changes nothing. When the journal grows, let [`MeshSync`](/guides/mesh/) do it: it only sends what the other device lacks, in small batches.

## How conflicts are settled

| What happens | Result |
| --- | --- |
| Two devices change **different fields** of the same row | Both changes stay |
| Two devices change **the same field** | The later change wins, on every device |
| One deletes the row, the other had changed it **before** | The row is deleted |
| One deletes the row, the other changes it **afterwards** | The later change stays |

“Later” does not depend only on the clock of each device. When a device receives a change, its next one is always dated after it, even if its clock is behind. Two devices that have not spoken to each other are compared by their clocks, then by their identifiers.

## Keep the journal in your own database

Write an `OpStore`. It has seven functions:

| Function | What it does |
| --- | --- |
| `append(op)` | Adds a line to the journal |
| `list({ sinceHlc })` | Returns the lines, all of them or those after a date |
| `loadClock()` and `saveClock(hlc)` | Read and keep the date of the last change |
| `loadRowState(entity, id)` | Returns the date of each field of a row, and that of its deletion |
| `saveFieldHlc(entity, id, field, stamp)` | Keeps the date of a field |
| `saveDeletedHlc(entity, id, stamp)` | Keeps the date of a deletion |

Then write a `Projection`, which has two:

| Function | What it does |
| --- | --- |
| `upsert(entity, id, fields)` | Creates the row or changes **only** the fields it is given |
| `remove(entity, id)` | Deletes the row |

The versions in memory fit in [a single short file](https://github.com/streamline-pulse/creeba/blob/main/packages/oplog/src/memory.ts): a good starting point.

## Lighten the journal

Over time, many lines no longer matter: a later one has replaced them. `compact` sorts them out and leaves the deleting to you:

```ts
import { compact } from '@streamline-pulse/creeba-oplog'

const monthAgo = Date.now() - 30 * 24 * 3600 * 1000
const { keep, drop } = compact(await store.list(), { before: { wall: monthAgo, counter: 0 } })
```

Replaying `keep` gives exactly the same result as replaying everything. `before` protects recent lines, which devices that have been away may still need.

## Rebuild the data

The journal is enough to rebuild everything, in an empty database for instance:

```ts
import { replay } from '@streamline-pulse/creeba-oplog'

await replay(await store.list(), new MemoryProjection())
```
