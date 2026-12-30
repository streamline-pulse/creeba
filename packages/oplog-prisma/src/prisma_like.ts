/**
 * Typage STRUCTUREL du client Prisma : le binding ne dépend d'aucun client
 * généré d'app. N'importe quel PrismaClient (relationnel ou Mongo) satisfait
 * cette forme. Les délégués sont accédés par nom de modèle.
 */
export interface PrismaDelegate {
  create: (args: unknown) => Promise<unknown>;
  update: (args: unknown) => Promise<unknown>;
  upsert: (args: unknown) => Promise<unknown>;
  updateMany: (args: unknown) => Promise<{ count: number }>;
  findUnique: (args: unknown) => Promise<unknown>;
  findMany: (args: unknown) => Promise<unknown[]>;
}

/**
 * Deux choix rendent un `PrismaClient` généré assignable sans conversion :
 * `$extends` est une MÉTHODE (paramètre comparé de façon bivariante, celui de
 * Prisma étant plus étroit que `unknown`), et l'index est `any`, seul type
 * d'index qu'une classe satisfait sans déclarer elle-même d'index.
 */
export interface PrismaLike {
  $extends(ext: unknown): unknown;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  [delegate: string]: any;
}

export function delegate(db: PrismaLike, model: string): PrismaDelegate {
  const d = (db as Record<string, unknown>)[model];
  if (!d) throw new Error(`creeba-oplog-prisma: modèle Prisma introuvable "${model}"`);
  return d as PrismaDelegate;
}
