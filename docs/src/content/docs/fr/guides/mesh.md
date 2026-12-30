---
title: Qui peut entrer
description: Donner à chaque appareil une carte signée, la vérifier sans internet et ne partager que ce qui le concerne.
---

Sur un réseau local, n’importe quel appareil peut frapper à la porte. Avec `creeba-mesh`, chacun présente une carte signée par votre organisation. Les autres la vérifient sur place, sans serveur et sans internet.

```bash
bun add @streamline-pulse/creeba-mesh
```

## Les clés

Votre organisation a une clé, chaque appareil aussi. La partie secrète ne quitte jamais son propriétaire. La partie publique sert d’identifiant.

```ts
import { nobleCrypto } from '@streamline-pulse/creeba-mesh'

const orgSecret = await nobleCrypto.generateSecretKey()
const orgKey = await nobleCrypto.publicKeyOf(orgSecret)
```

Gardez `orgSecret` en lieu sûr : qui la possède peut signer des cartes.

Sur un appareil, utilisez la même clé pour le transport et pour la carte. C’est ainsi que les autres savent que la carte appartient bien à l’appareil qui la présente :

```ts
import { generateSecretKey, IrohMdnsTransport, publicKeyOf } from '@streamline-pulse/creeba-iroh-mdns'

const deviceSecret = generateSecretKey() // une fois, puis gardez-la sur l’appareil
const deviceId = publicKeyOf(deviceSecret)
const transport = new IrohMdnsTransport({ secretKey: deviceSecret })
```

## Signer une carte

```ts
import { randomCertId, signMembership } from '@streamline-pulse/creeba-mesh'

const now = Math.floor(Date.now() / 1000)

const card = await signMembership(orgSecret, {
  v: 1,
  id: randomCertId(),
  iss: orgKey,
  nodePublicKey: deviceId,
  userId: 'ama',
  orgIds: ['boutique'],
  superPeer: false,
  iat: now,
  exp: now + 30 * 24 * 3600,
})
```

Cette carte ouvre `boutique` à l’appareil `deviceId` pendant trente jours. Les dates sont en secondes. Pour la remettre à un nouvel appareil, voir [Ajouter un appareil](/fr/guides/pairing/).

## Vérifier une carte

```ts
import { verifyMembership, type TrustAnchors } from '@streamline-pulse/creeba-mesh'

const anchors: TrustAnchors = {
  orgKeys: new Map([['boutique', orgKey]]),
  superPeerKey: null,
}

const verdict = await verifyMembership(card, { peerId: deviceId, anchors, myOrgIds: ['boutique'], now })
```

`verdict.ok` dit oui ou non. Quand c’est non, `verdict.reason` dit pourquoi :

| Raison | Ce qu’elle veut dire |
| --- | --- |
| `bad-signature` | La carte a été modifiée, ou signée avec une autre clé |
| `peer-mismatch` | La carte appartient à un autre appareil |
| `expired` | Sa date de fin est passée |
| `revoked` | Vous l’avez retirée |
| `untrusted-issuer` | Vous ne connaissez pas l’organisation qui l’a signée |
| `no-shared-org` | Vous n’avez aucune organisation en commun |

## Retirer une carte

Un téléphone perdu, une personne qui s’en va : ajoutez-les à vos `anchors`.

```ts
anchors.revokedCertIds = new Set([card.cert.id!])  // cette carte seulement
anchors.revokedNodeKeys = new Set([lostDeviceId])  // toutes les cartes de cet appareil
```

C’est à votre application de transmettre cette liste aux autres appareils. Celui qui ne l’a pas reçue accepte encore la carte jusqu’à sa date de fin : préférez des dates courtes, et renouvelez-les.

## Partager le journal entre membres

`MeshSync` réunit le tout : il vérifie les cartes, n’envoie à chaque appareil que ce qui concerne ses organisations, et rattrape ce qui manque.

```ts
import { CreebaSync } from '@streamline-pulse/creeba-core'
import { MeshSync, type MeshMsg } from '@streamline-pulse/creeba-mesh'
import { MemoryOpStore, MemoryProjection, OpLog } from '@streamline-pulse/creeba-oplog'

const store = new MemoryOpStore()
const data = new MemoryProjection()

const sync = new CreebaSync<MeshMsg>({
  transport,
  identity: { userId: 'ama', metadata: { memberships: [card] } },
  topic: 'ma-boutique',
})

const oplog = new OpLog(store, deviceId, {
  newId: () => crypto.randomUUID(),
  now: () => Date.now(),
  onLocalOp: (op) => mesh.onLocalOp(op),
})

const mesh = new MeshSync({
  sync,
  journal: {
    list: (options) => store.list(options),
    apply: (op) => oplog.applyRemote(op, data),
  },
  anchors: () => anchors,
  myOrgIds: () => ['boutique'],
})

sync.on('peer', (peer) => void mesh.onPeer(peer))
sync.on('peers', (peers) => void mesh.onPeers(peers))
sync.on('data', (message, from) => from && void mesh.onData(message, from))

await oplog.init()
mesh.start()
await sync.start()
```

Chaque changement doit dire à quelle organisation il appartient. Sans `orgId`, il reste sur l’appareil :

```ts
const fields = { quantity: 11 }
await data.upsert('Products', 'riz', fields)
await oplog.record({ entity: 'Products', entityId: 'riz', kind: 'upsert', fields, orgId: 'boutique' })
```

À partir de là :

- **Un appareil revient.** Il dit ce qu’il a déjà et ne reçoit que le reste.
- **Deux appareils ne se voient pas.** Les changements passent par un troisième, qui voit les deux.
- **Un appareil appartient à deux organisations.** Ce qu’il apprend de l’une n’est jamais transmis à un membre de l’autre seule.

`mesh.pullNow()` rattrape tout de suite, pour un bouton « Synchroniser ». `mesh.status()` donne le nombre d’appareils admis et l’heure du dernier changement reçu. Vos propres messages peuvent passer par la même session : `mesh.onData` renvoie `false` pour ceux qui ne le concernent pas.

## Un appareil qui relaie tout

Si vos organisations partagent un serveur, il peut transporter les changements de toutes. Donnez-lui une carte avec `superPeer: true`, signée avec une clé à part, et mettez la partie publique de cette clé dans `superPeerKey` sur chaque appareil. Sur le serveur, passez `isSuperPeer: true` à `MeshSync`. Vous pouvez très bien vous en passer.

## Protéger un secret dans le journal

Tous les membres d’une organisation lisent son journal. Pour un mot de passe ou une clé d’accès, chiffrez d’abord la valeur :

```ts
import { decryptSecret, encryptSecret, newSecretKey } from '@streamline-pulse/creeba-mesh'

const key = newSecretKey() // à ne donner qu’aux appareils concernés
const hidden = encryptSecret(key, 'mot de passe de l’imprimante')
const clear = decryptSecret(key, hidden)
```
