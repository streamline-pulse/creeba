# Handoff — creeba

Mis à jour le 2026-11-29. Aucun secret dans ce fichier.

## État en une ligne

Copie locale de `main` à `50bfd44` (2026-10-19, trames binaires), 2 commits de retard sur `origin/main` (release automatique `f5b450a` + merge `43f3238`). Ce commit embarque `bun.lock` modifié et le nouveau `docs/brief-dpg.md`.

## Rôle du dépôt

Creeba, couche P2P local-first open source (MIT) pour applications TypeScript : les bases restent locales, le réseau ne transporte que des payloads opaques. Paquets npm `@streamline-pulse/creeba-{core,ws,mesh,iroh-mdns,expo,oplog,oplog-prisma}`, exemples `examples/creeba-chat-{electrobun,elysia,expo}`, site de docs Astro dans `docs/` (creeba.com).

Utilisée en production par Pulse Insight (synchronisation LAN / hors ligne du poste de collecte, `Insight/pulse-insight-desktop`) ; présentée comme la brique « continuité hors ligne » de Streamline Pulse.

## Branches et déploiement

| Branche | Rôle |
| --- | --- |
| `main` | travail et release |
| `changeset-release/main` | PR de version ouverte par changesets |

`ci.yml` (push sur `main` et PR), `release.yml` (changesets : versionne et publie sur npm au merge de la PR de release), `docs.yml` (publie le site quand `docs/**` change).

## Travail récent

- 2026-10-19 : trames binaires, les octets voyagent bruts au lieu de base64 dans le JSON (core codec, iroh, ws) ; release publiée ensuite (`f5b450a`, distant).
- 2026-09-10 : mesh sert les réponses de pull par lots bornés.
- 2026-08-13/14 : confiance par organisation à la réception, `@noble/ciphers`, faux client Prisma pour oplog, docs.

## Changements en cours inclus dans ce commit

- `bun.lock` : résolution de `@types/bun` 1.4.3 et `undici-types` réorganisée (probablement un `bun install`, à confirmer).
- `docs/brief-dpg.md` (nouveau) : brief pour candidater au registre des Digital Public Goods (DPGA), les neuf indicateurs adaptés à Creeba, nettoyage avant soumission.

## À faire / points ouverts

1. `git pull` sur `main` (2 commits de release en retard) ; vérifier que `bun.lock` reste cohérent après le pull.
2. Dossier DPG (d'après le brief) : créer `docs/dpg/` (une page par indicateur), ajouter `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md` (absents), section *Governance* du README, rapport de licences des dépendances, documenter le relais iroh comme optionnel et auto-hébergeable.
3. `@streamline-pulse/creeba-expo` est en 0.1.0 quand le reste est en 6.x : aligner ou justifier.

## Sessions sources

- Récentes dingueries en IA — claude://claude.ai/epitaxy/local_0aa65d1d-81b8-4bb1-9daa-7b6b46bd453e
- Fonctionnalités, bugs et design — claude://claude.ai/epitaxy/local_7fe918e1-573e-42ff-a1ac-3b1f56350a25
