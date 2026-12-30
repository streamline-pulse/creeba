---
title: Les transports
description: Relier les appareils par le réseau local, par internet, par votre serveur ou par vos propres moyens.
---

Un transport est la route entre les appareils. Le reste de votre code ne bouge pas quand vous en changez.

| Où sont les appareils | Transport | Paquet |
| --- | --- | --- |
| Sur le même réseau | `IrohMdnsTransport` | `creeba-iroh-mdns` |
| N’importe où, si vous connaissez l’identifiant de l’un d’eux | `IrohMdnsTransport` avec `bootstrapPeers` | `creeba-iroh-mdns` |
| Derrière votre serveur, ou dans un navigateur | `WsClientTransport` et `WsServerTransport` | `creeba-ws` |
| Sur un téléphone | `IrohExpoTransport` | [`creeba-expo`](/fr/guides/expo/) |
| Dans un test | `MemoryNetwork` | [`creeba-core`](/fr/guides/core/#essayer-sans-réseau) |

## Par le réseau local

```ts
import { generateSecretKey, IrohMdnsTransport } from '@streamline-pulse/creeba-iroh-mdns'

const deviceSecret = generateSecretKey() // une fois, puis gardez-la sur l’appareil

const transport = new IrohMdnsTransport({
  protocol: 'mon-app/1',
  serviceType: 'mon-app',
  secretKey: deviceSecret,
})
```

Les appareils se trouvent tout seuls et se parlent par une liaison chiffrée ([iroh](https://www.iroh.computer)). Internet n’est pas nécessaire.

| Option | Ce qu’elle fait | Par défaut |
| --- | --- | --- |
| `protocol` | Seuls les appareils qui ont la même valeur se relient. Choisissez la vôtre | `creeba/0` |
| `serviceType` | Le nom sous lequel votre application s’annonce sur le réseau | `creeba` |
| `secretKey` | La clé de l’appareil. Sans elle, son identifiant change à chaque démarrage | une nouvelle |
| `allowPeer` | Reçoit un identifiant et dit s’il faut accepter la liaison | tout est accepté |
| `bootstrapPeers` | Identifiants des appareils à joindre par internet | aucun |
| `bootstrapIntervalMs` | Temps entre deux essais pour les joindre | 5 secondes |
| `maxFrameSize` | Plus gros message accepté | 16 Mio |

Il fonctionne avec Bun et Node. Pour voir ce qu’il fait, lancez votre programme avec `CREEBA_DEBUG=1`.

## Par internet

Donnez l’identifiant d’un appareil que vous connaissez, celui que `sync.start()` y a renvoyé :

```ts
const transport = new IrohMdnsTransport({
  protocol: 'mon-app/1',
  secretKey: deviceSecret,
  bootstrapPeers: [officeDeviceId],
})
```

Les deux appareils se relient directement quand leurs réseaux le permettent, et par un relais sinon. La liaison reste chiffrée de bout en bout. Si l’autre appareil est éteint, Creeba réessaie jusqu’à son retour.

Pour trouver et relayer les appareils, iroh utilise les serveurs publics de son projet. Ils transportent la liaison chiffrée et ne peuvent pas la lire.

Un seul appareil connu suffit : avec [`MeshSync`](/fr/guides/mesh/), il transmet les changements des autres.

## Par votre serveur

`creeba-ws` passe par un WebSocket, accepté presque partout. Votre serveur devient alors un appareil comme les autres, avec sa propre clé.

```bash
bun add @streamline-pulse/creeba-ws
```

Sur le serveur, ici avec Bun :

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

Sur les autres appareils :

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

Chaque côté prouve qu’il détient sa clé avant le premier message. Avec `expectedPeerId`, l’appareil refuse tout autre serveur que le vôtre. Si la liaison tombe, elle se rouvre toute seule.

Avec ce transport, le serveur lit les messages qu’il transporte. Utilisez `wss://` pour que personne d’autre ne le puisse.

### Dans un navigateur

`creeba-iroh-mdns` ne fonctionne pas dans un navigateur. Prenez plutôt les signatures de `@noble/curves` : les clés et les identifiants sont les mêmes.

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

## Plusieurs routes à la fois

```ts
import { CompositeTransport } from '@streamline-pulse/creeba-core'

const transport = new CompositeTransport([localTransport, serverTransport])
```

Un appareil joint par deux routes ne compte qu’une fois et reçoit chaque message une seule fois. Si une route se ferme, l’autre prend la suite. Donnez la même clé à tous les transports. Vous pouvez en ajouter un plus tard avec `transport.addTransport()`.

## Écrire le vôtre

Bluetooth, un câble, une messagerie : un transport est un objet qui compte sept fonctions.

```ts
interface SyncTransport<T> {
  start(): Promise<string>                         // renvoie l’identifiant de cet appareil
  join(topic: string): void                        // cherche les autres
  setIdentity(identity: Identity): void            // change ce qui est annoncé
  send(peerId: string, frame: WireFrame<T>): void  // à un appareil
  broadcast(frame: WireFrame<T>): void             // à tous
  destroy(): void
  on(event, callback): () => void
}
```

Il signale `peer-open` et `peer-close` quand un appareil arrive ou part, `frame` quand un message arrive, et `error` quand quelque chose se passe mal. Il n’a pas besoin de comprendre les messages. `encodeFrame` et `decodeFrame`, dans `creeba-core`, les transforment en octets et inversement.

[`MemoryTransport`](https://github.com/streamline-pulse/creeba/blob/main/packages/core/src/memory.ts) est l’exemple le plus court.
