/**
 * Vérification de TYPE, jamais exécutée : `bun run typecheck` (inclus dans
 * `build`) échoue si un client Prisma généré ne passe plus sans conversion.
 *
 * Le client ci-dessous reprend la forme de celui de Prisma 6 sans en dépendre :
 * une classe (donc sans signature d'index) dont `$extends` est une interface
 * appelable et générique, au paramètre bien plus étroit que `unknown`.
 */
import { createOpLog, PrismaOpStore, PrismaProjection } from "./src/index.ts";

interface ExtendsHook<ExtArgs> {
  extArgs: ExtArgs;
  <Q extends { [K in "projects" | "$allModels"]?: unknown }, C>(
    extension:
      | ((client: GeneratedClient) => { $extends: { extArgs: C } })
      | { name?: string; query?: Q; client?: C },
  ): GeneratedClient & C;
}

interface ProjectsDelegate {
  create<T extends { data: { id?: string; name: string } }>(args: T): Promise<{ id: string }>;
  readonly fields: { readonly id: unknown; readonly name: unknown };
}

declare class GeneratedClient {
  $connect(): Promise<void>;
  $extends: ExtendsHook<Record<never, never>>;
  get projects(): ProjectsDelegate;
}

declare const prisma: GeneratedClient;

createOpLog(prisma, { nodeId: "node-a", syncable: [] });
new PrismaOpStore(prisma);
new PrismaProjection(prisma);

// @ts-expect-error sans `$extends`, ce n'est pas un client Prisma
new PrismaOpStore({ projects: {} });
