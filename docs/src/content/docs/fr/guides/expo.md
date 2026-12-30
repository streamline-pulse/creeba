---
title: Expo
description: Utiliser Creeba dans une application iOS et Android, sur le même réseau que vos ordinateurs.
---

`creeba-expo` apporte le transport par réseau local aux applications iOS et Android faites avec Expo. Téléphones et ordinateurs peuvent alors se parler.

:::note
Ce module n’est pas encore sur npm. Pour l’instant, il s’utilise depuis le [dépôt](https://github.com/streamline-pulse/creeba/tree/main/packages/expo).
:::

## Partir de l’exemple

Le dépôt contient une petite application de discussion qui l’utilise :

```bash
git clone https://github.com/streamline-pulse/creeba
cd creeba
bun install
bun run build
cd examples/creeba-chat-expo
npx expo prebuild
npx expo run:android
```

Pour iOS, installez d’abord `cocoapods-spm` (`gem install cocoapods-spm`), puis lancez `npx expo run:ios`. Il faut iOS 17.5 ou plus récent.

Le module contient du code natif : il ne fonctionne pas dans Expo Go. Utilisez une [version de développement](https://docs.expo.dev/develop/development-builds/introduction/).

## Déclarer le module

Dans `app.json` :

```json
{
  "expo": {
    "plugins": [
      [
        "@streamline-pulse/creeba-expo",
        { "localNetworkUsageDescription": "Trouve les autres appareils de votre boutique." }
      ]
    ]
  }
}
```

La phrase est celle qu’iOS affiche en demandant l’accès au réseau local. Le module ajoute aussi les autorisations nécessaires à Android.

## Ouvrir une session

```ts
import { CreebaSync } from '@streamline-pulse/creeba-core'
import { IrohExpoTransport } from '@streamline-pulse/creeba-expo'

const sync = new CreebaSync<Message>({
  transport: new IrohExpoTransport<Message>(),
  identity: { userId: 'ama', metadata: { name: 'Ama' } },
  topic: 'ma-boutique',
})
await sync.start()
```

La clé de l’appareil est créée et gardée par le module : son identifiant reste le même d’un démarrage à l’autre.

## Parler aux ordinateurs

Sur téléphone, le protocole et le nom de service sont fixes. Donnez les mêmes à vos ordinateurs, sinon ils ne se verront pas :

```ts
const transport = new IrohMdnsTransport<Message>({
  protocol: 'creeba/chat/0',
  serviceType: 'creebachat',
})
```

Sur téléphone, les messages voyagent en JSON : envoyez un fichier sous forme de texte (base64), pas de `Uint8Array`.

## Dans un dépôt à plusieurs paquets

Si l’application s’arrête avec `PlatformConstants could not be found`, Metro a chargé deux copies de React Native. Faites-lui tout prendre dans l’application, comme dans la [configuration de l’exemple](https://github.com/streamline-pulse/creeba/blob/main/examples/creeba-chat-expo/metro.config.js).
