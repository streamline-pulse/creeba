---
title: Le journal
description: Noter chaque changement, le rejouer partout et amener tous les appareils au même résultat.
---

Le journal garde chaque changement sous forme de ligne datée : quelle fiche, quels champs, quel appareil. Les appareils s’échangent ces lignes et chacun aboutit au même résultat, quel que soit leur ordre d’arrivée.

```bash
bun add @streamline-pulse/creeba-oplog
```

Si votre application utilise Prisma, allez directement à [Avec Prisma](/fr/guides/prisma/) : tout ce qui suit y est déjà branché.

## Écrire et recevoir des changements

Le journal attend deux choses de vous : un endroit où garder ses lignes (`OpStore`) et une façon d’écrire un changement dans vos données (`Projection`). Pour commencer, prenez les versions en mémoire :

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

`deviceId` doit être différent sur chaque appareil et rester le même d’un démarrage à l’autre. `sync` est la session de [Envoyer et recevoir](/fr/guides/core/), ouverte avec `CreebaSync<Op>`.

Ne notez que les champs modifiés. C’est ce qui permet à deux personnes de modifier la même fiche sans s’effacer l’une l’autre.

## Rattraper une coupure

Le plus simple est de donner vos lignes à chaque appareil qui arrive :

```ts
sync.on('peer', async (peer) => {
  for (const op of await store.list()) sync.send(peer.peerId, op)
})
```

Une ligne déjà connue ne change rien. Quand le journal grossit, confiez ce travail à [`MeshSync`](/fr/guides/mesh/) : il n’envoie que ce qui manque à l’autre appareil, par petits lots.

## Comment les conflits se règlent

| Ce qui se passe | Résultat |
| --- | --- |
| Deux appareils modifient **des champs différents** de la même fiche | Les deux changements restent |
| Deux appareils modifient **le même champ** | Le changement le plus récent gagne, sur tous les appareils |
| L’un supprime la fiche, l’autre l’avait modifiée **avant** | La fiche est supprimée |
| L’un supprime la fiche, l’autre la modifie **après** | Le changement fait après reste |

« Le plus récent » ne dépend pas seulement de l’horloge de chaque appareil. Quand un appareil reçoit un changement, le suivant qu’il écrit est toujours daté après, même si son horloge retarde. Deux appareils qui ne se sont pas parlé sont départagés par leurs horloges, puis par leurs identifiants.

## Garder le journal dans votre base

Écrivez un `OpStore`. Il compte sept fonctions :

| Fonction | Ce qu’elle fait |
| --- | --- |
| `append(op)` | Ajoute une ligne au journal |
| `list({ sinceHlc })` | Renvoie les lignes, toutes ou celles d’après une date |
| `loadClock()` et `saveClock(hlc)` | Lisent et gardent la date du dernier changement |
| `loadRowState(entity, id)` | Renvoie la date de chaque champ d’une fiche, et celle de sa suppression |
| `saveFieldHlc(entity, id, field, stamp)` | Garde la date d’un champ |
| `saveDeletedHlc(entity, id, stamp)` | Garde la date d’une suppression |

Écrivez ensuite une `Projection`, qui en compte deux :

| Fonction | Ce qu’elle fait |
| --- | --- |
| `upsert(entity, id, fields)` | Crée la fiche ou modifie **seulement** les champs donnés |
| `remove(entity, id)` | Supprime la fiche |

Les versions en mémoire tiennent dans [un seul petit fichier](https://github.com/streamline-pulse/creeba/blob/main/packages/oplog/src/memory.ts) : un bon point de départ.

## Alléger le journal

Avec le temps, beaucoup de lignes ne servent plus : une autre, plus récente, les a remplacées. `compact` fait le tri et vous laisse les supprimer :

```ts
import { compact } from '@streamline-pulse/creeba-oplog'

const monthAgo = Date.now() - 30 * 24 * 3600 * 1000
const { keep, drop } = compact(await store.list(), { before: { wall: monthAgo, counter: 0 } })
```

Rejouer `keep` donne exactement le même résultat que tout rejouer. `before` protège les lignes récentes, dont un appareil longtemps absent peut encore avoir besoin.

## Reconstruire les données

Le journal suffit à tout reconstruire, par exemple dans une base vide :

```ts
import { replay } from '@streamline-pulse/creeba-oplog'

await replay(await store.list(), new MemoryProjection())
```
