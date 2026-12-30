---
title: Add a device
description: Invite a new device into the organisation with a code to copy or scan, without internet.
---

A new device has no card yet. A device that holds the key of the organisation makes an invitation, the new one answers it, and receives its card. Both only need to be on the same network.

This page follows on from [Who may come in](/guides/mesh/) and uses the same keys.

## 1. Make the invitation

On the device that holds the key:

```ts
import { bytesToHex, encodeInvite } from '@streamline-pulse/creeba-mesh'

const invite = {
  orgId: 'shop',
  orgPublicKey: orgKey,
  token: bytesToHex(crypto.getRandomValues(new Uint8Array(16))),
  exp: Math.floor(Date.now() / 1000) + 600,
}
const text = encodeInvite(invite)
```

`text` is a line to copy or to show as a QR code. It is good for ten minutes here. Whoever has it can ask to come in: only show it to the person concerned.

## 2. Answer it

The new device opens a session with the same `topic`, reads the invitation, and looks for a member of the organisation. It checks that member’s card before sending anything:

```ts
import {
  decodeInvite,
  verifyMembership,
  type PairingMsg,
  type SignedMembership,
} from '@streamline-pulse/creeba-mesh'

const invite = decodeInvite(text)
const now = Math.floor(Date.now() / 1000)
if (!invite || invite.exp < now) throw new Error('This invitation is no longer valid')

const check = (card: SignedMembership, peerId: string) =>
  verifyMembership(card, {
    peerId,
    anchors: { orgKeys: new Map([[invite.orgId, invite.orgPublicKey]]), superPeerKey: null },
    myOrgIds: [invite.orgId],
    now,
  })

sync.on('peer', async (peer) => {
  const cards = (peer.metadata?.memberships ?? []) as SignedMembership[]
  const verdicts = await Promise.all(cards.map((card) => check(card, peer.peerId)))
  if (!verdicts.some((verdict) => verdict.ok)) return
  sync.send(peer.peerId, {
    t: 'join-request',
    orgId: invite.orgId,
    token: invite.token,
    profile: { userId: 'kofi', firstName: 'Kofi', lastName: 'Mensah' },
  })
})
```

`sync` is opened here with `CreebaSync<PairingMsg>`.

## 3. Compare the code, then sign

The first device receives the request. It checks the invitation, then shows a six-digit code. The new device shows the same one, worked out from the same three values:

```ts
import { confirmationCode } from '@streamline-pulse/creeba-mesh'

const code = confirmationCode(orgKey, newDeviceId, invite.token)
```

If the two codes are the same, the person accepts, and the card goes out:

```ts
import { randomCertId, signMembership } from '@streamline-pulse/creeba-mesh'

const used = new Set<string>()

sync.on('data', async (message, from) => {
  if (message.t !== 'join-request' || !from) return
  const now = Math.floor(Date.now() / 1000)
  if (message.token !== invite.token || invite.exp < now || used.has(invite.token)) return
  used.add(invite.token)
  if (!(await askSomeone(confirmationCode(orgKey, from.peerId, invite.token), message.profile))) return

  const cert = await signMembership(orgSecret, {
    v: 1,
    id: randomCertId(),
    iss: orgKey,
    nodePublicKey: from.peerId,
    userId: message.profile.userId,
    orgIds: ['shop'],
    superPeer: false,
    iat: now,
    exp: now + 30 * 24 * 3600,
  })
  sync.send(from.peerId, { t: 'join-grant', cert })
})
```

`askSomeone` is your own screen: it shows the code and the profile, and returns `true` or `false`.

## 4. Keep the card

```ts
sync.on('data', async (message) => {
  if (message.t !== 'join-grant') return
  if (!(await check(message.cert, myDeviceId)).ok) return
  await saveCard(message.cert)
  await mesh.announce([message.cert])
})
```

`saveCard` keeps it on the device, for the next start. `mesh.announce` shows it to the others at once, and the new device receives the history of its organisation. Before that, add the key of the organisation to its `anchors`, and `shop` to `myOrgIds`.
