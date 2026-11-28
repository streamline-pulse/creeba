import { describe, expect, it } from "bun:test";
import { buildVectors } from "./vectors.ts";

describe("wire contract shared with the Rust crates", () => {
  it("the TypeScript packages still produce the frozen vectors", async () => {
    const frozen = await Bun.file(new URL("./vectors.json", import.meta.url)).json();
    expect(JSON.parse(JSON.stringify(await buildVectors()))).toEqual(frozen);
  });
});
