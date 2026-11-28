import { encodeFrame } from "../../packages/core/src/codec.ts";
import {
  HybridLogicalClock,
  MemoryOpStore,
  MemoryProjection,
  OpLog,
  compact,
  compareHlc,
  type Hlc,
  type Op,
  type RecordInput,
} from "../../packages/oplog/src/index.ts";
import {
  PeerTrust,
  batchBySize,
  bytesToHex,
  confirmationCode,
  decodeInvite,
  encodeInvite,
  encryptSecret,
  nobleCrypto,
  signMembership,
  verifyMembership,
  type MembershipCert,
  type MeshMsg,
  type SignedMembership,
  type TrustAnchors,
} from "../../packages/mesh/src/index.ts";

/**
 * Golden vectors of the wire contract, produced by the TypeScript packages.
 * The Rust crates must reproduce every expected value; regenerating them must
 * leave `vectors.json` unchanged, or the TypeScript side changed the contract.
 * Bytes inside values are written `{"$hex": "..."}`.
 */

const hex = (bytes: Uint8Array) => Buffer.from(bytes).toString("hex");

function tagged(value: unknown): unknown {
  if (value instanceof Uint8Array) return { $hex: hex(value) };
  if (Array.isArray(value)) return value.map(tagged);
  if (value && typeof value === "object")
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, tagged(v)]));
  return value;
}

function codecCases() {
  const values: [string, unknown][] = [
    ["empty object", {}],
    ["hello without metadata", { kind: "hello", userId: "u-1" }],
    ["hello with metadata", { kind: "hello", userId: "u-1", metadata: { name: "Awa", roles: ["agent"] } }],
    ["data with an op batch", { kind: "data", payload: { t: "ops", n: [1, 2], s: "é" } }],
    ["unicode and escapes", { text: "ligne\n\t\"cité\" \\ \u0001   😀 中文" }],
    ["numbers", { int: 42, neg: -7, big: 9007199254740991, half: 1.5, tenth: 0.1, zero: 0 }],
    ["nulls and booleans", { a: null, b: true, c: false, d: [null, true] }],
    ["a user object that looks like a marker stays JSON", { $bin: 0 }],
    ["key order is kept", { z: 1, a: 2, m: { y: 1, b: 2 } }],
    [
      "bytes travel as attachments",
      {
        kind: "data",
        payload: {
          chunk: new Uint8Array([0, 1, 2, 255]),
          nested: [{ part: new Uint8Array(Buffer.from("bonjour")) }],
          empty: new Uint8Array(0),
          label: "x",
        },
      },
    ],
    ["bytes at the root of a payload", { kind: "data", payload: new Uint8Array([9, 8, 7]) }],
    ["several attachments in order", [new Uint8Array([1]), { b: new Uint8Array([2, 2]) }, new Uint8Array([3, 3, 3])]],
  ];
  return values.map(([name, value]) => ({
    name,
    value: tagged(value),
    frame: hex(encodeFrame(value)),
  }));
}

function hlcCases() {
  const steps: ({ tick: number } | { receive: Hlc; now: number })[] = [
    { tick: 1000 },
    { tick: 1000 },
    { tick: 999 },
    { tick: 1005 },
    { receive: { wall: 1005, counter: 7 }, now: 1000 },
    { receive: { wall: 2000, counter: 3 }, now: 1500 },
    { receive: { wall: 1000, counter: 50 }, now: 2000 },
    { receive: { wall: 1000, counter: 0 }, now: 3000 },
    { tick: 2500 },
  ];
  const clock = new HybridLogicalClock();
  return steps.map((step) => ({
    ...step,
    expect: "tick" in step ? clock.tick(step.tick) : clock.receive(step.receive, step.now),
  }));
}

function compareCases() {
  const pairs: [Hlc, Hlc, string, string][] = [
    [{ wall: 1, counter: 0 }, { wall: 2, counter: 0 }, "a", "a"],
    [{ wall: 2, counter: 1 }, { wall: 2, counter: 0 }, "a", "b"],
    [{ wall: 2, counter: 1 }, { wall: 2, counter: 1 }, "a", "b"],
    [{ wall: 2, counter: 1 }, { wall: 2, counter: 1 }, "b", "a"],
    [{ wall: 2, counter: 1 }, { wall: 2, counter: 1 }, "same", "same"],
    [{ wall: 2, counter: 1 }, { wall: 2, counter: 1 }, "￿", "😀"],
  ];
  return pairs.map(([a, b, aNode, bNode]) => ({ a, b, aNode, bNode, expect: compareHlc(a, b, aNode, bNode) }));
}

type Step =
  | { node: string; now: number; record: RecordInput; expect: Op }
  | { node: string; now: number; apply: Op; expect: boolean };

interface Node {
  oplog: OpLog;
  store: MemoryOpStore;
  projection: MemoryProjection;
  now: number;
  nextId: string;
}

async function scenario(
  name: string,
  nodeIds: string[],
  script: (run: {
    record: (node: string, now: number, input: RecordInput) => Promise<Op>;
    apply: (node: string, now: number, op: Op) => Promise<boolean>;
  }) => Promise<void>,
) {
  let seq = 0;
  const nodes = new Map<string, Node>();
  for (const id of nodeIds) {
    const node = { store: new MemoryOpStore(), projection: new MemoryProjection(), now: 0, nextId: "" } as Node;
    node.oplog = new OpLog(node.store, id, {
      newId: () => `${name.replace(/\W+/g, "-")}-${++seq}`,
      now: () => node.now,
      onLocalOp: (op) => {
        if (op.kind === "delete") void node.projection.remove(op.entity, op.entityId);
        else void node.projection.upsert(op.entity, op.entityId, op.fields);
      },
    });
    await node.oplog.init();
    nodes.set(id, node);
  }
  const steps: Step[] = [];
  await script({
    record: async (id, now, input) => {
      const node = nodes.get(id)!;
      node.now = now;
      const op = await node.oplog.record(input);
      steps.push({ node: id, now, record: input, expect: JSON.parse(JSON.stringify(op)) });
      return op;
    },
    apply: async (id, now, op) => {
      const node = nodes.get(id)!;
      node.now = now;
      const applied = await node.oplog.applyRemote(op, node.projection);
      steps.push({ node: id, now, apply: JSON.parse(JSON.stringify(op)), expect: applied });
      return applied;
    },
  });
  const finals: Record<string, unknown> = {};
  for (const [id, node] of nodes) {
    finals[id] = {
      tables: Object.fromEntries([...node.projection.tables].map(([e, rows]) => [e, Object.fromEntries(rows)])),
      journal: (await node.store.list()).map((op) => op.id),
      clock: await node.store.loadClock(),
    };
  }
  return { name, nodes: nodeIds, steps, finals };
}

const upsert = (entityId: string, fields: Record<string, unknown>, entity = "Projects"): RecordInput => ({
  entity,
  entityId,
  kind: "upsert",
  fields,
});
const remove = (entityId: string, entity = "Projects"): RecordInput => ({ entity, entityId, kind: "delete" });

function prng(seed: number) {
  let state = seed >>> 0;
  return () => {
    state = (state * 1664525 + 1013904223) >>> 0;
    return state / 2 ** 32;
  };
}

async function scenarios() {
  const list = [];
  list.push(
    await scenario("lww on one field", ["a", "b"], async ({ record, apply }) => {
      const x = await record("a", 1000, upsert("p1", { name: "depuis-a" }));
      const y = await record("b", 1500, upsert("p1", { name: "depuis-b" }));
      await apply("b", 1600, x);
      await apply("a", 1600, y);
      await apply("a", 1700, y);
    }),
  );
  list.push(
    await scenario("distinct fields merge", ["a", "b"], async ({ record, apply }) => {
      const base = await record("a", 1000, upsert("p1", { name: "Alpha" }));
      await apply("b", 1000, base);
      const x = await record("a", 1001, upsert("p1", { name: "renommé-par-a" }));
      const y = await record("b", 1001, upsert("p1", { note: "annoté-par-b" }));
      await apply("b", 1002, x);
      await apply("a", 1002, y);
    }),
  );
  list.push(
    await scenario("a delete is not resurrected by an older write", ["a", "b"], async ({ record, apply }) => {
      const base = await record("a", 1000, upsert("p1", { name: "Alpha" }));
      await apply("b", 1000, base);
      const late = await record("b", 1001, upsert("p1", { name: "modifié-par-b" }));
      const gone = await record("a", 2000, remove("p1"));
      await apply("b", 2001, gone);
      await apply("a", 2001, late);
      await apply("b", 2002, gone);
    }),
  );
  list.push(
    await scenario("equal clocks break ties on the node id", ["a", "b"], async ({ record, apply }) => {
      const x = await record("a", 1000, upsert("p1", { name: "a", tag: 1 }));
      const y = await record("b", 1000, upsert("p1", { name: "b" }));
      await apply("a", 1000, y);
      await apply("b", 1000, x);
    }),
  );
  list.push(
    await scenario("actor and org ids travel with the op", ["a", "b"], async ({ record, apply }) => {
      const x = await record("a", 1000, {
        ...upsert("p1", { name: "x", nested: { deep: [1, { k: "v" }] } }),
        actorId: "user-1",
        orgId: "org-9",
      });
      await apply("b", 1000, x);
    }),
  );
  list.push(
    await scenario("random gossip between three nodes", ["a", "b", "c"], async ({ record, apply }) => {
      const random = prng(20261128);
      const ids = ["a", "b", "c"];
      const sent: Op[] = [];
      let now = 1000;
      for (let i = 0; i < 80; i++) {
        now += Math.floor(random() * 3);
        const node = ids[Math.floor(random() * 3)]!;
        if (sent.length === 0 || random() < 0.45) {
          const row = `p${Math.floor(random() * 4)}`;
          const input =
            random() < 0.15
              ? remove(row)
              : upsert(row, { [["name", "note", "size"][Math.floor(random() * 3)]!]: `${node}-${i}` });
          sent.push(await record(node, now, input));
        } else {
          await apply(node, now, sent[Math.floor(random() * sent.length)]!);
        }
      }
      for (const node of ids) for (const op of sent) await apply(node, now + 1, op);
    }),
  );
  return list;
}

async function compactionCases(fromScenarios: { name: string; steps: Step[] }[]) {
  const cases = [];
  for (const s of fromScenarios) {
    const ops = s.steps.filter((step): step is Extract<Step, { record: RecordInput }> => "record" in step).map((step) => step.expect);
    const middle = ops[Math.floor(ops.length / 2)]?.hlc;
    for (const before of [undefined, middle]) {
      const result = compact(ops, before ? { before } : {});
      cases.push({
        name: `${s.name}${before ? " (before)" : ""}`,
        ops,
        before: before ?? null,
        keep: result.keep.map((op) => op.id),
        drop: result.drop.map((op) => op.id),
      });
    }
  }
  return cases;
}

const NOW = 1_800_000_000;

async function fixedKey(seed: number) {
  const secretKey = Array.from({ length: 32 }, () => seed);
  return { secretKey, publicKey: await nobleCrypto.publicKeyOf(secretKey) };
}

interface WireAnchors {
  orgKeys: [string, string][];
  superPeerKey: string | null;
  revokedCertIds: string[];
  revokedNodeKeys: string[];
}

function toAnchors(a: WireAnchors): TrustAnchors {
  return {
    orgKeys: new Map(a.orgKeys),
    superPeerKey: a.superPeerKey,
    revokedCertIds: new Set(a.revokedCertIds),
    revokedNodeKeys: new Set(a.revokedNodeKeys),
  };
}

const plain = <T>(value: T): T => JSON.parse(JSON.stringify(value));

async function meshCases() {
  const [orgA, orgB, superKey, node, other] = await Promise.all([1, 2, 3, 4, 5].map(fixedKey));
  type Key = typeof orgA;
  const keys = [orgA, orgB, superKey, node, other].map((k) => ({
    secretKey: bytesToHex(k.secretKey),
    publicKey: k.publicKey,
  }));
  const cert = (issuer: Key, over: Partial<MembershipCert> = {}): MembershipCert => ({
    v: 1,
    id: "cert-1",
    iss: issuer.publicKey,
    nodePublicKey: node.publicKey,
    userId: "u-1",
    orgIds: ["org-a"],
    superPeer: false,
    iat: NOW - 60,
    exp: NOW + 3_600,
    ...over,
  });
  const sign = (issuer: Key, c: MembershipCert) => signMembership(issuer.secretKey, c);
  const withoutId = cert(orgA);
  delete withoutId.id;

  const certificateCases: [string, Key, MembershipCert][] = [
    ["an org certificate", orgA, cert(orgA)],
    ["without an id", orgA, withoutId],
    ["org ids are sorted before signing", orgA, cert(orgA, { orgIds: ["org-b", "org-a", "Zéta", "éclair"] })],
    [
      "a super-peer certificate",
      superKey,
      cert(superKey, { nodePublicKey: superKey.publicKey, orgIds: [], superPeer: true, userId: "superpeer" }),
    ],
  ];
  const certificates = [];
  for (const [name, issuer, c] of certificateCases) {
    const signed = await sign(issuer, c);
    certificates.push({ name, signed: plain(signed), signature: bytesToHex(signed.signature) });
  }

  const anchorsOf = (over: Partial<WireAnchors> = {}): WireAnchors => ({
    orgKeys: [
      ["org-a", orgA.publicKey],
      ["org-b", orgB.publicKey],
    ],
    superPeerKey: superKey.publicKey,
    revokedCertIds: [],
    revokedNodeKeys: [],
    ...over,
  });
  const tampered = await sign(orgA, cert(orgA));
  tampered.cert.userId = "someone-else";
  const verdictCases: [string, SignedMembership, string, WireAnchors, string[], boolean][] = [
    ["my org accepts its member", await sign(orgA, cert(orgA)), node.publicKey, anchorsOf(), ["org-a"], false],
    ["a tampered certificate", tampered, node.publicKey, anchorsOf(), ["org-a"], false],
    ["a certificate shown by another node", await sign(orgA, cert(orgA)), other.publicKey, anchorsOf(), ["org-a"], false],
    ["an expired certificate", await sign(orgA, cert(orgA, { exp: NOW })), node.publicKey, anchorsOf(), ["org-a"], false],
    [
      "a revoked certificate",
      await sign(orgA, cert(orgA)),
      node.publicKey,
      anchorsOf({ revokedCertIds: ["cert-1"] }),
      ["org-a"],
      false,
    ],
    [
      "a banned node",
      await sign(orgA, cert(orgA, { id: "cert-2" })),
      node.publicKey,
      anchorsOf({ revokedNodeKeys: [node.publicKey] }),
      ["org-a"],
      false,
    ],
    ["an unknown issuer", await sign(other, cert(other)), node.publicKey, anchorsOf(), ["org-a"], false],
    [
      "a member of an org I do not share",
      await sign(orgB, cert(orgB, { orgIds: ["org-b"] })),
      node.publicKey,
      anchorsOf(),
      ["org-a"],
      false,
    ],
    [
      "an org key speaks for its own org only",
      await sign(orgA, cert(orgA, { orgIds: ["org-a", "org-b"] })),
      node.publicKey,
      anchorsOf(),
      ["org-a", "org-b"],
      false,
    ],
    [
      "the super-peer speaks for the orgs it declares",
      await sign(superKey, cert(superKey, { orgIds: ["org-b", "org-a"] })),
      node.publicKey,
      anchorsOf(),
      ["org-a"],
      false,
    ],
    [
      "a super-peer certificate needs no shared org",
      await sign(superKey, cert(superKey, { nodePublicKey: superKey.publicKey, orgIds: [], superPeer: true })),
      superKey.publicKey,
      anchorsOf(),
      ["org-a"],
      false,
    ],
    [
      "a super-peer verifier accepts any member",
      await sign(orgB, cert(orgB, { orgIds: ["org-b"] })),
      node.publicKey,
      anchorsOf(),
      [],
      true,
    ],
    [
      "no super-peer key on a LAN mesh",
      await sign(superKey, cert(superKey)),
      node.publicKey,
      anchorsOf({ superPeerKey: null }),
      ["org-a"],
      false,
    ],
  ];
  const verdicts = [];
  for (const [name, signed, peerId, anchors, myOrgIds, verifierIsSuperPeer] of verdictCases) {
    const verdict = await verifyMembership(signed, {
      peerId,
      anchors: toAnchors(anchors),
      myOrgIds,
      now: NOW,
      verifierIsSuperPeer,
    });
    verdicts.push({ name, signed: plain(signed), peerId, anchors, myOrgIds, verifierIsSuperPeer, now: NOW, expect: verdict });
  }

  const trustAnchors = anchorsOf();
  const trust = new PeerTrust({
    anchors: () => toAnchors(trustAnchors),
    myOrgIds: () => ["org-a", "org-b"],
    now: () => NOW,
  });
  const evaluations = [];
  const sequence: SignedMembership[][] = [
    [],
    [await sign(orgA, cert(orgA, { exp: NOW - 1 })), await sign(orgA, cert(orgA, { id: "c2" }))],
    [await sign(orgA, cert(orgA, { id: "c2" }))],
    [await sign(orgA, cert(orgA, { id: "c2" })), await sign(orgB, cert(orgB, { id: "c3", orgIds: ["org-b"] }))],
    [await sign(other, cert(other))],
  ];
  for (const memberships of sequence) {
    const result = await trust.evaluate(node.publicKey, memberships);
    evaluations.push({ memberships: plain(memberships), expect: result });
  }

  const invites = [
    { orgId: "org-a", orgPublicKey: orgA.publicKey, token: "jeton-très-secret-éàü", exp: NOW + 900 },
    { orgId: "o", orgPublicKey: "ab", token: "t", exp: 1 },
    { orgId: "org-😀", orgPublicKey: orgB.publicKey, token: "xy", exp: NOW },
  ].map((invite) => ({ invite, encoded: encodeInvite(invite) }));
  const badInvites = [
    "n'importe quoi",
    "",
    encodeInvite({ orgId: "org-a", orgPublicKey: "", token: "t", exp: 1 }),
  ].map((encoded) => ({ encoded, expect: decodeInvite(encoded) }));
  const codes = [
    ["org-key", "node-key", "token"],
    [orgA.publicKey, node.publicKey, "jeton-éà😀"],
    ["", "", ""],
  ].map(([org, joiner, token]) => ({ org, joiner, token, code: confirmationCode(org!, joiner!, token!) }));

  const op = (n: number, text: string): Op => ({
    id: `op-${n}`,
    hlc: { wall: 1000 + n, counter: 0 },
    nodeId: node.publicKey,
    orgId: "org-a",
    entity: "Projects",
    entityId: `p${n}`,
    kind: "upsert",
    fields: { name: text },
  });
  const batchOps = Array.from({ length: 12 }, (_, i) => op(i, i % 3 === 0 ? "😀".repeat(40) : "x".repeat(30 * i)));
  const batches = [100, 400, 1_000, 100_000].map((max) => ({
    max,
    sizes: batchBySize(batchOps, max).map((b) => b.length),
  }));

  const msgs: MeshMsg[] = [
    {
      t: "pull",
      sinceHlc: null,
      have: { [node.publicKey]: { wall: 5, counter: 1 }, [orgA.publicKey]: { wall: 3, counter: 0 } },
    },
    { t: "pull", sinceHlc: null },
    { t: "pull", sinceHlc: { wall: 9, counter: 2 } },
    { t: "ops", ops: [batchOps[0]!, (({ id, hlc, nodeId, ...rest }) => ({ id, hlc, nodeId, actorId: "user-9", ...rest }))(batchOps[1]!)] },
  ];
  const messages = msgs.map((msg) => ({ msg, json: JSON.stringify(msg) }));

  return { now: NOW, keys, certificates, verdicts, evaluations, invites, badInvites, codes, batchOps, batches, messages };
}

async function secretBoxCases() {
  const key = Array.from({ length: 32 }, (_, i) => i);
  return ["", "ascii", "héllo 😀 — mot de passe"].map((plaintext) => ({
    key: bytesToHex(key),
    plaintext,
    sealed: encryptSecret(key, plaintext),
  }));
}

export async function buildVectors() {
  const convergence = await scenarios();
  return {
    contract: "creeba wire 1",
    codec: codecCases(),
    hlc: hlcCases(),
    compare: compareCases(),
    convergence,
    compaction: await compactionCases(convergence),
    mesh: await meshCases(),
    secretBox: await secretBoxCases(),
  };
}

if (import.meta.main) {
  const path = new URL("./vectors.json", import.meta.url);
  const vectors = await buildVectors();
  const file = Bun.file(path);
  if (await file.exists()) {
    const frozen = await file.json();
    if (frozen.secretBox) vectors.secretBox = frozen.secretBox;
  }
  await Bun.write(path, JSON.stringify(vectors, null, 2) + "\n");
  console.log(`wrote ${path.pathname}`);
}
