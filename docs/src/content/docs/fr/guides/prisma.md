---
title: Avec Prisma
description: Vos écritures alimentent le journal toutes seules, et les changements des autres appareils arrivent dans vos tables.
---

Avec ce paquet, votre code change à peine : vous écrivez avec Prisma comme d’habitude, et chaque changement entre dans [le journal](/fr/guides/oplog/).

```bash
bun add @streamline-pulse/creeba-oplog @streamline-pulse/creeba-oplog-prisma
```

## Préparer le schéma

Le journal a besoin de trois tables : `SyncOps`, `SyncClock` et `SyncFieldState`. Copiez-les dans votre schéma depuis le fichier livré avec le paquet :

| Base de données | Fichier à copier |
| --- | --- |
| PostgreSQL, MySQL, SQLite, CockroachDB | [`prisma/relational.prisma`](https://github.com/streamline-pulse/creeba/blob/main/packages/oplog-prisma/prisma/relational.prisma) |
| MongoDB | [`prisma/mongo.prisma`](https://github.com/streamline-pulse/creeba/blob/main/packages/oplog-prisma/prisma/mongo.prisma) |

Chaque table partagée doit avoir un `id` unique d’un appareil à l’autre, un champ pour l’organisation et un champ `deleted` :

```prisma
model Products {
  id       String  @id @default(uuid())
  shopId   String
  name     String
  quantity Int     @default(0)
  deleted  Boolean @default(false)
}
```

## Brancher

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

`as unknown as PrismaLike` ne sert qu’à rassurer TypeScript : tous les clients Prisma conviennent. Il est nécessaire jusqu’à la version 7.0.1 ; les versions suivantes acceptent le client tel quel.

- **`model`** est le nom que vous utilisez dans votre code (`prisma.products`), et **`entity`** celui du schéma (`Products`).
- **`orgField`** est le champ qui dit à quelle organisation la ligne appartient.
- **`omit`** liste les champs qui ne doivent jamais quitter l’appareil : `omit: ['password']`.

Écrivez ensuite avec `client` au lieu de `prisma` :

```ts
const db = client as typeof prisma

await db.products.create({ data: { id: 'riz', shopId: 'boutique', name: 'Riz', quantity: 12 } })
await db.products.update({ where: { id: 'riz' }, data: { quantity: 11 } })
```

La seconde écriture ne note que `quantity`, le seul champ modifié.

Pour rattraper une coupure, branchez le journal sur [`MeshSync`](/fr/guides/mesh/). La fonction `list` qu’il demande est celle de `store`, que `createOpLog` renvoie aussi.

## Ce qui entre dans le journal

| Vous écrivez avec | Dans le journal |
| --- | --- |
| `create`, `createManyAndReturn`, `upsert` | Toute la ligne |
| `update` | Les champs modifiés |
| `update` avec `deleted: true` | Une suppression |
| `createMany`, `updateMany`, `delete`, `deleteMany` | Rien |
| Une ligne écrite à l’intérieur d’une autre (`create` imbriqué) | Rien |

Pour supprimer une ligne partagée, mettez donc `deleted` à `true`, et écartez les lignes supprimées à la lecture. Les champs `id`, `createdAt` et `updatedAt` ne voyagent pas comme des changements : donnez une valeur par défaut aux deux dates.

## Avec MongoDB

Copiez `mongo.prisma`, puis ajoutez un réglage :

```ts
createOpLog(prisma as unknown as PrismaLike, { nodeId: deviceId, keyStrategy: 'synthetic', syncable })
```

Utilisez Prisma 6 avec MongoDB : Prisma 7 ne s’y connecte pas encore.
