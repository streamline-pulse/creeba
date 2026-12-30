---
title: Envoyer et recevoir
description: Envoyer des messages entre appareils, savoir qui est présent et demander ce qu’on a manqué.
---

`CreebaSync` est la pièce à laquelle votre application s’adresse. Elle annonce votre appareil, tient la liste des autres et transporte vos messages. Elle ne regarde jamais dedans et n’enregistre rien : les deux restent entre vos mains.

## Ouvrir une session

```ts
import { CreebaSync } from '@streamline-pulse/creeba-core'
import { IrohMdnsTransport } from '@streamline-pulse/creeba-iroh-mdns'

const sync = new CreebaSync<Message>({
  transport: new IrohMdnsTransport<Message>(),
  identity: { userId: 'ama', metadata: { name: 'Ama', place: 'caisse' } },
  topic: 'ma-boutique',
})

const { publicKey } = await sync.start()
```

- **`identity`** est ce que les autres voient de vous. `metadata` est libre : un nom, un rôle, une photo.
- **`topic`** réunit les appareils. Ce n’est pas un mot de passe : pour choisir qui entre, voir [Qui peut entrer](/fr/guides/mesh/).
- **`publicKey`** est l’identifiant de cet appareil sur le réseau.

## Parler aux autres

```ts
sync.broadcast(message)          // à tous les appareils reliés
sync.send(peer.peerId, message)  // à l’un d’eux
```

Un message peut être tout ce que JSON sait contenir. Entre ordinateurs, vous pouvez aussi y glisser un `Uint8Array`, pour une photo ou un fichier : les octets voyagent tels quels.

## Suivre ce qui se passe

```ts
sync.on('data', (message, from) => {})  // un message est arrivé
sync.on('peer', (peer) => {})           // un appareil vient d’entrer
sync.on('peers', (peers) => {})         // la liste des appareils a changé
sync.on('status', (status) => {})       // cet appareil est prêt
```

`on` renvoie une fonction qui arrête l’écoute. Quand vous en avez fini avec la session, appelez `sync.destroy()`.

Si votre présence change en cours de session, annoncez-la de nouveau :

```ts
sync.setIdentity({ userId: 'ama', metadata: { name: 'Ama', place: 'réserve' } })
```

## Demander ce qu’on a manqué

Un appareil éteint a manqué des messages. Quand un autre arrive, demandez-lui la suite. Vos messages prennent alors trois formes :

```ts
interface Note {
  id: string
  text: string
  at: number
}

type Message =
  | { kind: 'note'; note: Note }
  | { kind: 'missing'; since: number }
  | { kind: 'history'; notes: Note[] }
```

```ts
const notes = new Map<string, Note>()
const keep = (note: Note) => notes.set(note.id, note)
const latest = () => Math.max(0, ...[...notes.values()].map((note) => note.at))

sync.on('peer', (peer) => sync.send(peer.peerId, { kind: 'missing', since: latest() }))

sync.on('data', (message, from) => {
  if (message.kind === 'note') keep(message.note)
  if (message.kind === 'history') message.notes.forEach(keep)
  if (message.kind === 'missing' && from) {
    const missing = [...notes.values()].filter((note) => note.at > message.since)
    sync.send(from.peerId, { kind: 'history', notes: missing })
  }
})
```

Chaque note a son propre `id` : la recevoir deux fois ne change rien.

Cela suffit pour une liste qui ne fait que s’allonger, écrite par des appareils à la même heure. Dès que plusieurs personnes modifient les mêmes choses, prenez [le journal](/fr/guides/oplog/) : il fait ce travail et règle les conflits.

## Essayer sans réseau

`MemoryNetwork` relie des appareils à l’intérieur d’un seul programme. Vous pouvez couper la liaison puis la rétablir, ce qui permet de tester facilement votre application pendant une coupure :

```ts
import { CreebaSync, MemoryNetwork } from '@streamline-pulse/creeba-core'

const network = new MemoryNetwork<string>()
const caisse = new CreebaSync({ transport: network.transport('caisse'), identity: { userId: 'caisse' }, topic: 'test' })
const reserve = new CreebaSync({ transport: network.transport('reserve'), identity: { userId: 'reserve' }, topic: 'test' })

await caisse.start()
await reserve.start()

network.partition('caisse', 'reserve')  // ils ne s’entendent plus
network.heal('caisse', 'reserve')       // ils se retrouvent
```
