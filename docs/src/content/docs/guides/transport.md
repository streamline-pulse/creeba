---
title: Transports
description: Link devices over the local network, through the internet, through your server, or by your own means.
---

A transport is the road between devices. The rest of your code stays the same when you change it.

| Where the devices are | Transport | Package |
| --- | --- | --- |
| On the same network | `IrohMdnsTransport` | `creeba-iroh-mdns` |
| Anywhere, when you know the identifier of one of them | `IrohMdnsTransport` with `bootstrapPeers` | `creeba-iroh-mdns` |
| Behind your server, or in a browser | `WsClientTransport` and `WsServerTransport` | `creeba-ws` |
| On a phone | `IrohExpoTransport` | [`creeba-expo`](/guides/expo/) |
| In a test | `MemoryNetwork` | [`creeba-core`](/guides/core/#test-without-a-network) |

## On the local network

```ts
import { generateSecretKey, IrohMdnsTransport } from '@streamline-pulse/creeba-iroh-mdns'

const deviceSecret = generateSecretKey() // once, then keep it on the device

const transport = new IrohMdnsTransport({
  protocol: 'my-app/1',
  serviceType: 'my-app',
  secretKey: deviceSecret,
})
```

Devices find each other by themselves and talk over an encrypted link ([iroh](https://www.iroh.computer)). Internet is not needed.

| Option | What it does | Default |
| --- | --- | --- |
| `protocol` | Only devices with the same value can connect. Choose your own | `creeba/0` |
| `serviceType` | The name under which your app announces itself on the network | `creeba` |
| `secretKey` | The key of the device. Without it, its identifier changes at each start | a new one |
| `allowPeer` | Receives an identifier and says whether to accept the link | accepts all |
| `bootstrapPeers` | Identifiers of the devices to reach through the internet | none |
| `bootstrapIntervalMs` | Time between two attempts to reach them | 5 seconds |
| `maxFrameSize` | Largest message accepted | 16 MiB |

It runs on Bun and Node. To see what it does, start your program with `CREEBA_DEBUG=1`.

## Through the internet

Give the identifier of a device you know, the one `sync.start()` returned there:

```ts
const transport = new IrohMdnsTransport({
  protocol: 'my-app/1',
  secretKey: deviceSecret,
  bootstrapPeers: [officeDeviceId],
})
```

The two devices connect directly when their networks allow it, and through a relay otherwise. The link stays encrypted from end to end. If the other device is off, Creeba tries again until it comes back.

To find and relay devices, iroh uses the public servers of its project. They carry the encrypted link and cannot read it.

One known device is enough: with [`MeshSync`](/guides/mesh/), it passes on the changes of the others.

## Through your server

`creeba-ws` goes over a WebSocket, which passes almost everywhere. Your server is then a device like the others, with its own key.

```bash
bun add @streamline-pulse/creeba-ws
```

On the server, here with Bun:

```ts
import { publicKeyOf, sign, verify } from '@streamline-pulse/creeba-iroh-mdns'
import { WsServerTransport, type WsAttachment } from '@streamline-pulse/creeba-ws'

const transport = new WsServerTransport({
  id: publicKeyOf(serverSecret),
  sign: (message) => sign(serverSecret, message),
  verify,
})

Bun.serve<{ link?: WsAttachment }>({
  port: 8787,
  fetch: (request, server) =>
    server.upgrade(request, { data: {} }) ? undefined : new Response('Creeba', { status: 426 }),
  websocket: {
    open(ws) {
      ws.data.link = transport.attach({ send: (data) => ws.send(data), close: () => ws.close() })
    },
    message(ws, data) {
      ws.data.link?.onMessage(typeof data === 'string' ? data : new Uint8Array(data))
    },
    close(ws) {
      ws.data.link?.onClose()
    },
  },
})
```

On the other devices:

```ts
import { WsClientTransport } from '@streamline-pulse/creeba-ws'

const transport = new WsClientTransport({
  url: 'wss://sync.example.com',
  id: publicKeyOf(deviceSecret),
  sign: (message) => sign(deviceSecret, message),
  verify,
  expectedPeerId: serverId,
})
```

Each side proves that it holds its key before the first message. With `expectedPeerId`, the device refuses any other server than yours. If the link drops, it opens again by itself.

With this transport, the server reads the messages it carries. Use `wss://` so that nobody else can.

### In a browser

`creeba-iroh-mdns` does not run in a browser. Take the signatures from `@noble/curves` instead: the keys and identifiers are the same.

```ts
import { ed25519 } from '@noble/curves/ed25519.js'
import { bytesToHex, hexToBytes } from '@streamline-pulse/creeba-mesh'

const secret = Uint8Array.from(deviceSecret)

const transport = new WsClientTransport({
  url: 'wss://sync.example.com',
  id: bytesToHex(ed25519.getPublicKey(secret)),
  sign: (message) => Array.from(ed25519.sign(message, secret)),
  verify: (id, message, signature) => ed25519.verify(Uint8Array.from(signature), message, hexToBytes(id)),
  expectedPeerId: serverId,
})
```

## Several roads at once

```ts
import { CompositeTransport } from '@streamline-pulse/creeba-core'

const transport = new CompositeTransport([localTransport, serverTransport])
```

A device reached by two roads counts only once, and receives each message once. If one road closes, the other takes over. Give the same key to every transport. You can add one later with `transport.addTransport()`.

## Write your own

Bluetooth, a cable, a message service: a transport is an object with seven functions.

```ts
interface SyncTransport<T> {
  start(): Promise<string>                         // returns the identifier of this device
  join(topic: string): void                        // looks for the others
  setIdentity(identity: Identity): void            // changes what is announced
  send(peerId: string, frame: WireFrame<T>): void  // to one device
  broadcast(frame: WireFrame<T>): void             // to all
  destroy(): void
  on(event, callback): () => void
}
```

It reports `peer-open` and `peer-close` when a device arrives or leaves, `frame` when a message comes in, and `error` when something goes wrong. It does not need to understand the messages. `encodeFrame` and `decodeFrame`, from `creeba-core`, turn them into bytes and back.

[`MemoryTransport`](https://github.com/streamline-pulse/creeba/blob/main/packages/core/src/memory.ts) is the shortest example.
