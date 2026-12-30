---
title: Who may come in
description: Give each device a signed card, check it without internet, and only share what concerns it.
---

On a local network, any device can knock. With `creeba-mesh`, each one shows a card signed by your organisation. The others check it on the spot, without a server and without internet.

```bash
bun add @streamline-pulse/creeba-mesh
```

## The keys

Your organisation has a key, and so does each device. The secret part never leaves its owner. The public part serves as an identifier.

```ts
import { nobleCrypto } from '@streamline-pulse/creeba-mesh'

const orgSecret = await nobleCrypto.generateSecretKey()
const orgKey = await nobleCrypto.publicKeyOf(orgSecret)
```

Keep `orgSecret` in a safe place: whoever holds it can sign cards.

On a device, use the same key for the transport and for the card. That is how the others know the card belongs to the device showing it:

```ts
import { generateSecretKey, IrohMdnsTransport, publicKeyOf } from '@streamline-pulse/creeba-iroh-mdns'

const deviceSecret = generateSecretKey() // once, then keep it on the device
const deviceId = publicKeyOf(deviceSecret)
const transport = new IrohMdnsTransport({ secretKey: deviceSecret })
```

## Sign a card

```ts
import { randomCertId, signMembership } from '@streamline-pulse/creeba-mesh'

const now = Math.floor(Date.now() / 1000)

const card = await signMembership(orgSecret, {
  v: 1,
  id: randomCertId(),
  iss: orgKey,
  nodePublicKey: deviceId,
  userId: 'ama',
  orgIds: ['shop'],
  superPeer: false,
  iat: now,
  exp: now + 30 * 24 * 3600,
})
```

This card lets the device `deviceId` into `shop` for thirty days. Dates are in seconds. To hand it to a new device, see [Add a device](/guides/pairing/).

## Check a card

```ts
import { verifyMembership, type TrustAnchors } from '@streamline-pulse/creeba-mesh'

const anchors: TrustAnchors = {
  orgKeys: new Map([['shop', orgKey]]),
  superPeerKey: null,
}

const verdict = await verifyMembership(card, { peerId: deviceId, anchors, myOrgIds: ['shop'], now })
```

`verdict.ok` says yes or no. When it is no, `verdict.reason` says why:

| Reason | What it means |
| --- | --- |
| `bad-signature` | The card was altered, or signed with another key |
| `peer-mismatch` | The card belongs to another device |
| `expired` | Its end date has passed |
| `revoked` | You have withdrawn it |
| `untrusted-issuer` | You do not know the organisation that signed it |
| `no-shared-org` | You have no organisation in common |

## Withdraw a card

A lost phone, a person who leaves: add them to your `anchors`.

```ts
anchors.revokedCertIds = new Set([card.cert.id!])  // this card only
anchors.revokedNodeKeys = new Set([lostDeviceId])  // every card of this device
```

It is up to your app to pass this list on to the other devices. A device that has not received it still accepts the card until its end date: prefer short dates, and renew them.

## Share the journal between members

`MeshSync` puts everything together: it checks the cards, sends each device only what concerns its organisations, and catches up what is missing.

```ts
import { CreebaSync } from '@streamline-pulse/creeba-core'
import { MeshSync, type MeshMsg } from '@streamline-pulse/creeba-mesh'
import { MemoryOpStore, MemoryProjection, OpLog } from '@streamline-pulse/creeba-oplog'

const store = new MemoryOpStore()
const data = new MemoryProjection()

const sync = new CreebaSync<MeshMsg>({
  transport,
  identity: { userId: 'ama', metadata: { memberships: [card] } },
  topic: 'my-shop',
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
  myOrgIds: () => ['shop'],
})

sync.on('peer', (peer) => void mesh.onPeer(peer))
sync.on('peers', (peers) => void mesh.onPeers(peers))
sync.on('data', (message, from) => from && void mesh.onData(message, from))

await oplog.init()
mesh.start()
await sync.start()
```

Each change must say which organisation it belongs to. Without `orgId`, it stays on the device:

```ts
const fields = { quantity: 11 }
await data.upsert('Products', 'rice', fields)
await oplog.record({ entity: 'Products', entityId: 'rice', kind: 'upsert', fields, orgId: 'shop' })
```

From there:

- **A device comes back.** It says what it already has and receives only the rest.
- **Two devices cannot see each other.** The changes go through a third one that sees both.
- **A device belongs to two organisations.** What it hears from one is never passed on to a member of the other alone.

`mesh.pullNow()` catches up at once, for a “Sync now” button. `mesh.status()` gives the number of admitted devices and the time of the last change received. Your own messages can share the same session: `mesh.onData` returns `false` for those that are not for it.

## A device that relays everything

If your organisations share a server, it can carry the changes of all of them. Give it a card with `superPeer: true`, signed with a key of its own, and put the public part of that key in `superPeerKey` on every device. On the server, pass `isSuperPeer: true` to `MeshSync`. You can do without it entirely.

## Protect a secret in the journal

Every member of an organisation reads its journal. For a password or an access key, encrypt the value first:

```ts
import { decryptSecret, encryptSecret, newSecretKey } from '@streamline-pulse/creeba-mesh'

const key = newSecretKey() // to give only to the devices that need it
const hidden = encryptSecret(key, 'printer password')
const clear = decryptSecret(key, hidden)
```
