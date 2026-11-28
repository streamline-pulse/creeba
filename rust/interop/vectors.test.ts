import { describe, expect, it } from "bun:test";
import { decryptSecret } from "../../packages/mesh/src/index.ts";
import { buildVectors } from "./vectors.ts";

describe("wire contract shared with the Rust crates", () => {
  it("the TypeScript packages still produce the frozen vectors", async () => {
    const frozen = await Bun.file(new URL("./vectors.json", import.meta.url)).json();
    const built = JSON.parse(JSON.stringify(await buildVectors()));
    delete built.secretBox;
    const { secretBox, ...rest } = frozen;
    expect(built).toEqual(rest);
    for (const sealed of secretBox as { key: string; plaintext: string; sealed: string }[])
      expect(decryptSecret(Buffer.from(sealed.key, "hex"), sealed.sealed)).toBe(sealed.plaintext);
  });
});
