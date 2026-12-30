---
title: Send and receive
description: Send messages between devices, follow who is present, and ask for what you missed.
---

`CreebaSync` is the piece your app talks to. It announces your device, keeps the list of the others, and carries your messages. It never looks inside them, and it saves nothing: both stay in your hands.

## Open a session

```ts
import { CreebaSync } from '@streamline-pulse/creeba-core'
import { IrohMdnsTransport } from '@streamline-pulse/creeba-iroh-mdns'

const sync = new CreebaSync<Message>({
  transport: new IrohMdnsTransport<Message>(),
  identity: { userId: 'ama', metadata: { name: 'Ama', place: 'till' } },
  topic: 'my-shop',
})

const { publicKey } = await sync.start()
```

- **`identity`** is what the others see of you. `metadata` is free: a name, a role, a picture.
- **`topic`** brings devices together. It is not a password: to choose who may come in, see [Who may come in](/guides/mesh/).
- **`publicKey`** is the identifier of this device on the network.

## Talk to the others

```ts
sync.broadcast(message)          // to every connected device
sync.send(peer.peerId, message)  // to one of them
```

A message can be anything JSON can hold. Between computers, you can also put a `Uint8Array` anywhere in it, for a photo or a file: the bytes travel as they are.

## Follow what happens

```ts
sync.on('data', (message, from) => {})  // a message arrived
sync.on('peer', (peer) => {})           // a device has just come in
sync.on('peers', (peers) => {})         // the list of devices has changed
sync.on('status', (status) => {})       // this device is ready
```

`on` returns a function that stops the listening. When you are done with the session, call `sync.destroy()`.

If your presence changes while the session is open, announce it again:

```ts
sync.setIdentity({ userId: 'ama', metadata: { name: 'Ama', place: 'storeroom' } })
```

## Ask for what you missed

A device that was off has missed messages. When another one comes in, ask it for the rest. Your messages then take three forms:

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

Each note has its own `id`, so receiving it twice changes nothing.

This is enough for a list that only grows, written by devices whose clocks agree. As soon as several people change the same things, use [the journal](/guides/oplog/): it does this work, and it settles conflicts.

## Test without a network

`MemoryNetwork` links devices inside a single program. You can cut the link and bring it back, which makes it easy to test what your app does during a cut:

```ts
import { CreebaSync, MemoryNetwork } from '@streamline-pulse/creeba-core'

const network = new MemoryNetwork<string>()
const till = new CreebaSync({ transport: network.transport('till'), identity: { userId: 'till' }, topic: 'test' })
const storeroom = new CreebaSync({ transport: network.transport('storeroom'), identity: { userId: 'storeroom' }, topic: 'test' })

await till.start()
await storeroom.start()

network.partition('till', 'storeroom')  // they no longer hear each other
network.heal('till', 'storeroom')       // they meet again
```
