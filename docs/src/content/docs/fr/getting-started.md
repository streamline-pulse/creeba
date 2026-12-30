---
title: Premiers pas
description: Installer Creeba et envoyer un premier changement d’un appareil à un autre.
---

Creeba relie les appareils qui font tourner votre application. Chacun garde ses données, et ils s’envoient leurs changements directement. Vous décidez de la forme d’un changement et de l’endroit où il est enregistré : Creeba le transporte, c’est tout.

## Installer

```bash
bun add @streamline-pulse/creeba-core @streamline-pulse/creeba-iroh-mdns
```

Le premier paquet contient la logique. Le second trouve les autres appareils sur le réseau local et ouvre avec eux une liaison chiffrée. Il fonctionne avec Bun et Node.

## Envoyer un premier changement

Enregistrez ce fichier sous le nom `device.ts` :

```ts
import { CreebaSync } from '@streamline-pulse/creeba-core'
import { IrohMdnsTransport } from '@streamline-pulse/creeba-iroh-mdns'

interface Change {
  product: string
  quantity: number
}

const name = process.argv[2] ?? 'caisse'

const sync = new CreebaSync<Change>({
  transport: new IrohMdnsTransport<Change>(),
  identity: { userId: name },
  topic: 'ma-boutique',
})

sync.on('data', (change, from) => console.log(`${from?.userId} annonce`, change))
sync.on('peer', (peer) => {
  console.log(`${peer.userId} est là`)
  sync.broadcast({ product: 'riz', quantity: 11 })
})

await sync.start()
```

Lancez-le ensuite deux fois, dans deux terminaux ou sur deux ordinateurs du même réseau :

```bash
bun device.ts caisse
```

```bash
bun device.ts reserve
```

Chacun salue l’autre, puis affiche le changement reçu. C’est le `topic` qui les réunit : seuls les appareils qui ont le même se rencontrent.

## Rattraper une coupure

Ce que vous venez d’écrire envoie chaque changement une seule fois. Un appareil éteint à ce moment-là le manque. Deux façons d’y répondre :

- **Vous gardez l’historique vous-même.** Quand un appareil arrive, demandez-lui ce qui vous manque. Voir [Envoyer et recevoir](/fr/guides/core/).
- **Vous utilisez le journal.** Chaque changement est noté, daté et rejoué dans le même ordre partout. Voir [Le journal](/fr/guides/oplog/).

## Choisir la suite

| Vous voulez | À lire |
| --- | --- |
| Garder une base d’accord sur plusieurs appareils | [Le journal](/fr/guides/oplog/) |
| Ne laisser entrer que les appareils de votre organisation | [Qui peut entrer](/fr/guides/mesh/) |
| Passer par internet ou par votre serveur | [Les transports](/fr/guides/transport/) |
| Utiliser Creeba dans une application mobile | [Expo](/fr/guides/expo/) |
