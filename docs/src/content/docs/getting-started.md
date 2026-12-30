---
title: First steps
description: Install Creeba and send a first change from one device to another.
---

Creeba links the devices that run your app. Each one keeps its own data, and they send their changes to each other directly. You decide what a change looks like and where it is saved: Creeba only carries it.

## Install

```bash
bun add @streamline-pulse/creeba-core @streamline-pulse/creeba-iroh-mdns
```

The first package holds the logic. The second one finds the other devices on the local network and opens an encrypted link with them. It works with Bun and Node.

## Send a first change

Save this file as `device.ts`:

```ts
import { CreebaSync } from '@streamline-pulse/creeba-core'
import { IrohMdnsTransport } from '@streamline-pulse/creeba-iroh-mdns'

interface Change {
  product: string
  quantity: number
}

const name = process.argv[2] ?? 'till'

const sync = new CreebaSync<Change>({
  transport: new IrohMdnsTransport<Change>(),
  identity: { userId: name },
  topic: 'my-shop',
})

sync.on('data', (change, from) => console.log(`${from?.userId} says`, change))
sync.on('peer', (peer) => {
  console.log(`${peer.userId} is here`)
  sync.broadcast({ product: 'rice', quantity: 11 })
})

await sync.start()
```

Then start it twice, in two terminals or on two computers of the same network:

```bash
bun device.ts till
```

```bash
bun device.ts storeroom
```

Each one greets the other, then prints the change it received. The `topic` is what brings them together: only devices with the same topic meet.

## Catch up after a cut

What you have just written sends each change once. A device that was off at that moment misses it. Two ways to deal with that:

- **You keep the history yourself.** When a device arrives, ask it for what you are missing. See [Send and receive](/guides/core/).
- **You use the journal.** Each change is written down, dated and replayed in the same order everywhere. See [The journal](/guides/oplog/).

## Choose what comes next

| You want to | Read |
| --- | --- |
| Keep a database in agreement on several devices | [The journal](/guides/oplog/) |
| Let in only the devices of your organisation | [Who may come in](/guides/mesh/) |
| Go through the internet or through your server | [Transports](/guides/transport/) |
| Use Creeba in a mobile app | [Expo](/guides/expo/) |
