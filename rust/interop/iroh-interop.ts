import { CreebaSync } from "../../packages/core/src/index.ts";
import { IrohMdnsTransport } from "../../packages/iroh-mdns/src/index.ts";

/**
 * Live interop between the TypeScript iroh transport and the Rust one: the
 * Rust peer dials a TypeScript ticket, a TypeScript peer dials a Rust ticket,
 * then both discover each other over mDNS. Each side checks the other's
 * payload, raw bytes included.
 *
 *   bun rust/interop/iroh-interop.ts            # builds and runs the Rust example
 *   CREEBA_INTEROP_BIN=path bun rust/interop/iroh-interop.ts
 */

const TOPIC = "creeba-interop";
const TIMEOUT_MS = 60_000;

type Payload = { from: string; text: string; chunk: Uint8Array };

const pattern = () => Uint8Array.from({ length: 256 }, (_, i) => i);
const ours = (): Payload => ({ from: "ts", text: "héllo 😀", chunk: pattern() });

function isTheirs(payload: unknown): boolean {
  const p = payload as Partial<Payload>;
  return (
    p?.from === "rust" &&
    p.text === "héllo 😀" &&
    p.chunk instanceof Uint8Array &&
    p.chunk.length === 256 &&
    p.chunk.every((byte, i) => byte === i)
  );
}

function rust(args: string[]) {
  const bin = process.env.CREEBA_INTEROP_BIN;
  const cmd = bin
    ? [bin, ...args]
    : ["cargo", "run", "-q", "--manifest-path", "rust/Cargo.toml", "-p", "creeba-iroh", "--example", "interop", "--", ...args];
  const child = Bun.spawn(cmd, { stdout: "pipe", stderr: "inherit" });
  const lines: string[] = [];
  const waiters: { prefix: string; resolve: (line: string) => void }[] = [];
  void (async () => {
    const decoder = new TextDecoder();
    let rest = "";
    for await (const chunk of child.stdout) {
      rest += decoder.decode(chunk);
      let index: number;
      while ((index = rest.indexOf("\n")) >= 0) {
        const line = rest.slice(0, index).trim();
        rest = rest.slice(index + 1);
        lines.push(line);
        for (const w of waiters.filter((w) => line.startsWith(w.prefix))) w.resolve(line);
      }
    }
  })();
  const line = (prefix: string) =>
    new Promise<string>((resolve) => {
      const found = lines.find((l) => l.startsWith(prefix));
      if (found) resolve(found);
      else waiters.push({ prefix, resolve });
    });
  return { child, line };
}

function withTimeout<T>(promise: Promise<T>, what: string): Promise<T> {
  return Promise.race([
    promise,
    new Promise<T>((_, reject) => setTimeout(() => reject(new Error(`timed out: ${what}`)), TIMEOUT_MS)),
  ]);
}

async function round(name: string, serviceType: string, mode: "ts-listens" | "rust-listens" | "mdns") {
  const transport = new IrohMdnsTransport<Payload>({ serviceType });
  const sync = new CreebaSync<Payload>({ transport, identity: { userId: "ts" }, topic: TOPIC });
  let received!: () => void;
  const gotRust = new Promise<void>((resolve) => (received = resolve));
  sync.on("peer", (peer) => {
    if (peer.userId === "rust") sync.send(peer.peerId, ours());
  });
  sync.on("data", (payload, from) => {
    if (from?.userId === "rust" && isTheirs(payload)) received();
    else console.error(`  unexpected payload from ${from?.userId}`);
  });
  await sync.start();

  let peer: ReturnType<typeof rust>;
  if (mode === "ts-listens") {
    const ticket = (transport as unknown as { ticket: string }).ticket;
    peer = rust(["dial", ticket]);
  } else if (mode === "rust-listens") {
    peer = rust(["listen"]);
    const ticket = (await withTimeout(peer.line("TICKET "), "the Rust ticket")).slice(7);
    await (transport as unknown as { dial: (t: string) => Promise<void> }).dial(ticket);
  } else {
    peer = rust(["mdns", serviceType]);
  }
  try {
    await withTimeout(gotRust, `${name}: the Rust payload`);
    const code = await withTimeout(peer.child.exited, `${name}: the Rust peer`);
    if (code !== 0) throw new Error(`${name}: the Rust peer exited with ${code}`);
    console.log(`  ok  ${name}`);
  } finally {
    peer.child.kill();
    sync.destroy();
  }
}

const rounds: [string, string, "ts-listens" | "rust-listens" | "mdns"][] = [
  ["Rust dials a TypeScript ticket", "cbi1", "ts-listens"],
  ["TypeScript dials a Rust ticket", "cbi2", "rust-listens"],
];
if (!process.env.CREEBA_SKIP_MDNS) rounds.push(["TypeScript and Rust find each other over mDNS", "cbi3", "mdns"]);

let failed = 0;
for (const [name, serviceType, mode] of rounds) {
  try {
    await round(name, serviceType, mode);
  } catch (err) {
    failed += 1;
    console.error(`  KO  ${name}: ${(err as Error).message}`);
  }
}
console.log(failed === 0 ? "iroh interop: all rounds passed" : `iroh interop: ${failed} round(s) failed`);
process.exit(failed === 0 ? 0 : 1);
