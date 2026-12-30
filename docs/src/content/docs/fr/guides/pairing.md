---
title: Ajouter un appareil
description: Inviter un nouvel appareil dans l’organisation avec un code à copier ou à scanner, sans internet.
---

Un nouvel appareil n’a pas encore de carte. Un appareil qui détient la clé de l’organisation fait une invitation, le nouveau y répond et reçoit sa carte. Il suffit qu’ils soient sur le même réseau.

Cette page fait suite à [Qui peut entrer](/fr/guides/mesh/) et reprend les mêmes clés.

## 1. Faire l’invitation

Sur l’appareil qui détient la clé :

```ts
import { bytesToHex, encodeInvite } from '@streamline-pulse/creeba-mesh'

const invite = {
  orgId: 'boutique',
  orgPublicKey: orgKey,
  token: bytesToHex(crypto.getRandomValues(new Uint8Array(16))),
  exp: Math.floor(Date.now() / 1000) + 600,
}
const text = encodeInvite(invite)
```

`text` est une ligne à copier, ou à montrer en QR code. Elle est valable ici dix minutes. Qui la possède peut demander à entrer : ne la montrez qu’à la personne concernée.

## 2. Y répondre

Le nouvel appareil ouvre une session avec le même `topic`, lit l’invitation et cherche un membre de l’organisation. Il vérifie la carte de ce membre avant d’envoyer quoi que ce soit :

```ts
import {
  decodeInvite,
  verifyMembership,
  type PairingMsg,
  type SignedMembership,
} from '@streamline-pulse/creeba-mesh'

const invite = decodeInvite(text)
const now = Math.floor(Date.now() / 1000)
if (!invite || invite.exp < now) throw new Error('Cette invitation n’est plus valable')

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

`sync` est ouverte ici avec `CreebaSync<PairingMsg>`.

## 3. Comparer le code, puis signer

Le premier appareil reçoit la demande. Il vérifie l’invitation, puis affiche un code à six chiffres. Le nouveau affiche le même, calculé à partir des trois mêmes valeurs :

```ts
import { confirmationCode } from '@streamline-pulse/creeba-mesh'

const code = confirmationCode(orgKey, newDeviceId, invite.token)
```

Si les deux codes sont identiques, la personne accepte et la carte part :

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
    orgIds: ['boutique'],
    superPeer: false,
    iat: now,
    exp: now + 30 * 24 * 3600,
  })
  sync.send(from.peerId, { t: 'join-grant', cert })
})
```

`askSomeone` est votre propre écran : il montre le code et le profil, et renvoie `true` ou `false`.

## 4. Garder la carte

```ts
sync.on('data', async (message) => {
  if (message.t !== 'join-grant') return
  if (!(await check(message.cert, myDeviceId)).ok) return
  await saveCard(message.cert)
  await mesh.announce([message.cert])
})
```

`saveCard` la garde sur l’appareil, pour le prochain démarrage. `mesh.announce` la montre aussitôt aux autres, et le nouvel appareil reçoit l’historique de son organisation. Avant cela, ajoutez la clé de l’organisation à ses `anchors`, et `boutique` à `myOrgIds`.
