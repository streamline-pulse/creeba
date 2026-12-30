---
"@streamline-pulse/creeba-oplog-prisma": patch
---

Accept a generated `PrismaClient` in `createOpLog`, `PrismaOpStore` and `PrismaProjection` without a cast. `PrismaLike` rejected it with TS2345; only the type changes, not the behaviour.
