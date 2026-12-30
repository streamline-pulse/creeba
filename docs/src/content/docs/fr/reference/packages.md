---
title: Les paquets
description: Ce que fait chaque paquet de Creeba, où il fonctionne et ce qu’il vous donne.
---

Ne prenez que ce qu’il vous faut. Le cœur suffit pour échanger des messages. Les autres s’y ajoutent.

| Paquet | Ce qu’il fait | Où il fonctionne |
| --- | --- | --- |
| [`creeba-core`](#creeba-core) | Envoie, reçoit, suit qui est présent | Partout |
| [`creeba-iroh-mdns`](#creeba-iroh-mdns) | Relie les appareils par le réseau local ou par internet | Bun, Node |
| [`creeba-ws`](#creeba-ws) | Relie les appareils par votre serveur | Partout |
| [`creeba-oplog`](#creeba-oplog) | Tient le journal et règle les conflits | Partout |
| [`creeba-oplog-prisma`](#creeba-oplog-prisma) | Branche le journal sur Prisma | Bun, Node |
| [`creeba-mesh`](#creeba-mesh) | Vérifie les cartes et partage le journal entre membres | Partout |
| [`creeba-expo`](#creeba-expo) | Relie les téléphones par le réseau local | iOS, Android |

Tous les noms commencent par `@streamline-pulse/`. Les paquets publiés sur npm portent le même numéro de version : mettez-les à jour ensemble. La liste des changements est sur [GitHub](https://github.com/streamline-pulse/creeba/releases).

Pour Rust, voir le [guide Rust](/fr/guides/rust/).

## creeba-core

| Nom | Rôle |
| --- | --- |
| `CreebaSync` | Une session : `start`, `send`, `broadcast`, `peers`, `setIdentity`, `on`, `destroy` |
| `CompositeTransport` | Plusieurs transports en un |
| `MemoryNetwork`, `MemoryTransport` | Un réseau à l’intérieur d’un programme, pour les tests |
| `encodeFrame`, `decodeFrame` | Transforment un message en octets et inversement |
| `SyncTransport` | Ce qu’un transport doit fournir |

Guide : [Envoyer et recevoir](/fr/guides/core/).

## creeba-iroh-mdns

| Nom | Rôle |
| --- | --- |
| `IrohMdnsTransport` | Le transport |
| `generateSecretKey`, `publicKeyOf` | Créent la clé d’un appareil, donnent son identifiant |
| `sign`, `verify` | Signent un message, vérifient une signature |

Guide : [Les transports](/fr/guides/transport/).

## creeba-ws

| Nom | Rôle |
| --- | --- |
| `WsClientTransport` | Sur l’appareil : ouvre la liaison et la rouvre si elle tombe |
| `WsServerTransport` | Sur le serveur : `attach` reçoit chaque connexion |

Guide : [Par votre serveur](/fr/guides/transport/#par-votre-serveur).

## creeba-oplog

| Nom | Rôle |
| --- | --- |
| `OpLog` | Le journal : `init`, `record`, `applyRemote` |
| `OpStore`, `Projection` | Ce que vous écrivez pour utiliser votre propre base |
| `MemoryOpStore`, `MemoryProjection` | Les mêmes, en mémoire |
| `replay` | Reconstruit les données à partir du journal |
| `compact` | Sépare les lignes utiles des autres |

Guide : [Le journal](/fr/guides/oplog/).

## creeba-oplog-prisma

| Nom | Rôle |
| --- | --- |
| `createOpLog` | Renvoie `client`, `oplog`, `store`, `projection`, `ready` et `onLocalOp` |
| `PrismaOpStore`, `PrismaProjection` | Les deux pièces, séparément |

Guide : [Avec Prisma](/fr/guides/prisma/).

## creeba-mesh

| Nom | Rôle |
| --- | --- |
| `MeshSync` | Admet les membres, partage le journal, rattrape les coupures |
| `signMembership`, `verifyMembership` | Signent une carte, la vérifient |
| `randomCertId` | Donne un numéro à une carte, pour pouvoir la retirer |
| `encodeInvite`, `decodeInvite`, `confirmationCode` | Invitent un nouvel appareil |
| `encryptSecret`, `decryptSecret`, `newSecretKey` | Cachent une valeur dans le journal |
| `nobleCrypto` | Clés et signatures, partout |

Guides : [Qui peut entrer](/fr/guides/mesh/) et [Ajouter un appareil](/fr/guides/pairing/).

## creeba-expo

| Nom | Rôle |
| --- | --- |
| `IrohExpoTransport` | Le transport pour iOS et Android |

Il n’est pas encore sur npm. Guide : [Expo](/fr/guides/expo/).
