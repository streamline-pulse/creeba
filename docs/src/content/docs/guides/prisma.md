---
title: With Prisma
description: Your writes feed the journal by themselves, and changes from other devices go into your tables.
---

With this package your code hardly changes: you write through Prisma as usual, and each change goes into [the journal](/guides/oplog/).

```bash
bun add @streamline-pulse/creeba-oplog @streamline-pulse/creeba-oplog-prisma
```

## Prepare the schema

The journal needs three tables: `SyncOps`, `SyncClock` and `SyncFieldState`. Copy them into your schema from the file shipped with the package:

| Database | File to copy |
| --- | --- |
| PostgreSQL, MySQL, SQLite, CockroachDB | [`prisma/relational.prisma`](https://github.com/streamline-pulse/creeba/blob/main/packages/oplog-prisma/prisma/relational.prisma) |
| MongoDB | [`prisma/mongo.prisma`](https://github.com/streamline-pulse/creeba/blob/main/packages/oplog-prisma/prisma/mongo.prisma) |

Each table you share needs an `id` that is unique across devices, a field for the organisation, and a `deleted` field:

```prisma
model Products {
  id       String  @id @default(uuid())
  shopId   String
  name     String
  quantity Int     @default(0)
  deleted  Boolean @default(false)
}
```

## Connect

```ts
import { createOpLog, type PrismaLike } from '@streamline-pulse/creeba-oplog-prisma'

const { client, oplog, projection, ready, onLocalOp } = createOpLog(prisma as unknown as PrismaLike, {
  nodeId: deviceId,
  syncable: [{ model: 'products', entity: 'Products', orgField: 'shopId' }],
})
await ready

onLocalOp((op) => sync.broadcast(op))
sync.on('data', (op) => oplog.applyRemote(op, projection))
```

`as unknown as PrismaLike` only reassures TypeScript: any Prisma client works. It is needed up to version 7.0.1; later versions accept the client as it is.

- **`model`** is the name you use in your code (`prisma.products`), and **`entity`** the name in the schema (`Products`).
- **`orgField`** is the field that says which organisation the row belongs to.
- **`omit`** lists the fields that must never leave the device: `omit: ['password']`.

Then write with `client` instead of `prisma`:

```ts
const db = client as typeof prisma

await db.products.create({ data: { id: 'rice', shopId: 'shop', name: 'Rice', quantity: 12 } })
await db.products.update({ where: { id: 'rice' }, data: { quantity: 11 } })
```

The second write only records `quantity`, the one field that changed.

To catch up after a cut, connect the journal to [`MeshSync`](/guides/mesh/). The `list` function it asks for is that of `store`, which `createOpLog` also returns.

## What goes into the journal

| You write with | In the journal |
| --- | --- |
| `create`, `createManyAndReturn`, `upsert` | The whole row |
| `update` | The changed fields |
| `update` with `deleted: true` | A deletion |
| `createMany`, `updateMany`, `delete`, `deleteMany` | Nothing |
| A row written inside another one (nested `create`) | Nothing |

So to delete a shared row, set `deleted` to `true`, and leave out the deleted rows when you read. The `id`, `createdAt` and `updatedAt` fields do not travel as changes: give the two dates a default value.

## With MongoDB

Copy `mongo.prisma`, then add one setting:

```ts
createOpLog(prisma as unknown as PrismaLike, { nodeId: deviceId, keyStrategy: 'synthetic', syncable })
```

Use Prisma 6 with MongoDB: Prisma 7 does not connect to it yet.
