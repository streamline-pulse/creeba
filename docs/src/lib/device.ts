import { CreebaSync, type MemoryNetwork } from '@streamline-pulse/creeba-core'
import {
  MeshSync,
  nobleCrypto,
  signMembership,
  type MeshMsg,
  type SignedMembership,
  type TrustAnchors,
} from '@streamline-pulse/creeba-mesh'
import { MemoryOpStore, MemoryProjection, OpLog, type Op } from '@streamline-pulse/creeba-oplog'

/** A device of the demonstration: the packages as they are published, over a network held in memory. */

export const SHOP = 'shop'
export const ENTITY = 'Products'
export interface Key {
  secret: number[]
  id: string
}
export interface Device {
  id: string
  sync: CreebaSync<MeshMsg>
  mesh: MeshSync
  store: MemoryOpStore
  products: MemoryProjection
  write(entityId: string, fields: Record<string, unknown>): Promise<Op>
  receive(op: Op): Promise<boolean>
}

const seconds = () => Math.floor(Date.now() / 1000)

export async function newKey(): Promise<Key> {
  const secret = await nobleCrypto.generateSecretKey()
  return { secret, id: await nobleCrypto.publicKeyOf(secret) }
}

export const card = (shop: Key, nodePublicKey: string, userId: string, exp = seconds() + 86_400): Promise<SignedMembership> =>
  signMembership(shop.secret, { v: 1, iss: shop.id, nodePublicKey, userId, orgIds: [SHOP], superPeer: false, iat: seconds() - 60, exp })

export async function newDevice(network: MemoryNetwork<MeshMsg>, shop: Key, name: string, changed: () => void): Promise<Device> {
  const key = await newKey()
  const membership = await card(shop, key.id, name)
  const store = new MemoryOpStore()
  const products = new MemoryProjection()
  const oplog = new OpLog(store, key.id, {
    newId: () => crypto.randomUUID(),
    now: () => Date.now(),
    onLocalOp: (op) => mesh.onLocalOp(op),
  })
  const anchors: TrustAnchors = { orgKeys: new Map([[SHOP, shop.id]]), superPeerKey: null }
  const sync = new CreebaSync<MeshMsg>({
    transport: network.transport(key.id),
    identity: { userId: name, metadata: { memberships: [membership] } },
    topic: SHOP,
  })
  const mesh = new MeshSync({
    sync,
    journal: { list: (options) => store.list(options), apply: (op) => oplog.applyRemote(op, products) },
    anchors: () => anchors,
    myOrgIds: () => [SHOP],
    catchUpIntervalMs: null,
  })
  sync.on('peer', (peer) => void mesh.onPeer(peer).then(changed))
  sync.on('peers', (peers) => void mesh.onPeers(peers).then(changed))
  sync.on('data', (message, from) => {
    if (from) void mesh.onData(message, from).then(changed)
  })
  await oplog.init()
  return {
    id: key.id,
    sync,
    mesh,
    store,
    products,
    receive: (op) => oplog.applyRemote(op, products),
    async write(entityId, fields) {
      await products.upsert(ENTITY, entityId, fields)
      return oplog.record({ entity: ENTITY, entityId, kind: 'upsert', fields, orgId: SHOP })
    },
  }
}
