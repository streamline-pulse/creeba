---
title: Expo
description: Use Creeba in an iOS and Android app, on the same network as your computers.
---

`creeba-expo` brings the local network transport to iOS and Android apps made with Expo. Phones and computers can then talk to each other.

:::note
This module is not on npm yet. For now, you use it from the [repository](https://github.com/streamline-pulse/creeba/tree/main/packages/expo).
:::

## Start from the example

The repository holds a small chat app that uses it:

```bash
git clone https://github.com/streamline-pulse/creeba
cd creeba
bun install
bun run build
cd examples/creeba-chat-expo
npx expo prebuild
npx expo run:android
```

For iOS, install `cocoapods-spm` first (`gem install cocoapods-spm`), then run `npx expo run:ios`. You need iOS 17.5 or later.

The module contains native code: it does not run in Expo Go. Use a [development build](https://docs.expo.dev/develop/development-builds/introduction/).

## Declare the module

In `app.json`:

```json
{
  "expo": {
    "plugins": [
      [
        "@streamline-pulse/creeba-expo",
        { "localNetworkUsageDescription": "Finds the other devices of your shop." }
      ]
    ]
  }
}
```

The sentence is the one iOS shows when it asks for access to the local network. The plugin also adds the permissions Android needs.

## Open a session

```ts
import { CreebaSync } from '@streamline-pulse/creeba-core'
import { IrohExpoTransport } from '@streamline-pulse/creeba-expo'

const sync = new CreebaSync<Message>({
  transport: new IrohExpoTransport<Message>(),
  identity: { userId: 'ama', metadata: { name: 'Ama' } },
  topic: 'my-shop',
})
await sync.start()
```

The key of the device is created and kept by the module: its identifier stays the same from one start to the next.

## Talk to computers

On phones, the protocol and the service name are fixed. Give the same ones to your computers, otherwise they will not see each other:

```ts
const transport = new IrohMdnsTransport<Message>({
  protocol: 'creeba/chat/0',
  serviceType: 'creebachat',
})
```

On phones, messages travel as JSON: send a file as text (base64), not as a `Uint8Array`.

## In a monorepo

If the app stops with `PlatformConstants could not be found`, Metro has loaded two copies of React Native. Make it take them all from the app, as in the [example’s configuration](https://github.com/streamline-pulse/creeba/blob/main/examples/creeba-chat-expo/metro.config.js).
