import { MemoryNetwork } from '@streamline-pulse/creeba-core'
import { isMissingFrom, verifyMembership, type MeshMsg, type TrustAnchors } from '@streamline-pulse/creeba-mesh'
import { MemoryOpStore, MemoryProjection, OpLog, type Op } from '@streamline-pulse/creeba-oplog'
import { card, ENTITY, newDevice, newKey, SHOP, type Device } from './device'

/** The living part of the home page: two devices, a network to cut, the journal, the ties, the cards. */

const lang = document.documentElement.lang === 'fr' ? 'fr' : 'en'
const say = (en: string, fr: string) => (lang === 'fr' ? fr : en)
const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T
const make = <K extends keyof HTMLElementTagNameMap>(tag: K, props: Partial<HTMLElementTagNameMap[K]> = {}, ...children: (Node | string)[]) => {
  const element = document.createElement(tag)
  Object.assign(element as object, props)
  element.append(...children)
  return element
}

// ---- Two devices -----------------------------------------------------------

interface Product {
  name: string
  quantity: number
  order: boolean
  rank: number
}
const TRAVEL = matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 420
const PLACES = [say('the till', 'la caisse'), say('the storeroom', 'la réserve')]
const network = new MemoryNetwork<MeshMsg>(TRAVEL)
const demo = byId('demo')
const cut = byId<HTMLButtonElement>('cut')
let devices: Device[] = []
let online = true
let seeded = 0

const rowsOf = (device: Device) =>
  Object.entries(device.products.rows(ENTITY) as unknown as Record<string, Product>).sort(([, a], [, b]) => a.rank - b.rank)

function drawRow(device: Device, id: string) {
  const called = (name: string) => row.querySelector('.p-name')!.textContent + ', ' + name
  const less = make('button', { type: 'button', textContent: '−' })
  const more = make('button', { type: 'button', textContent: '+' })
  const quantity = make('output', { className: 'p-qty' })
  const order = make('input', { type: 'checkbox' })
  const row = make(
    'li',
    {},
    make('span', { className: 'p-name' }),
    make('span', { className: 'p-step' }, less, quantity, more),
    make('label', { className: 'p-order' }, order, make('span', { textContent: say('To order', 'À commander') })),
  )
  row.dataset.id = id
  const now = () => device.products.row(ENTITY, id) as unknown as Product
  const write = (fields: Partial<Product>) => void device.write(id, fields).then(draw)
  less.addEventListener('click', () => write({ quantity: Math.max(0, now().quantity - 1) }))
  more.addEventListener('click', () => write({ quantity: now().quantity + 1 }))
  order.addEventListener('change', () => write({ order: order.checked }))
  queueMicrotask(() => {
    less.setAttribute('aria-label', called(say('one less', 'un de moins')))
    more.setAttribute('aria-label', called(say('one more', 'un de plus')))
    order.setAttribute('aria-label', called(say('to order', 'à commander')))
  })
  return row
}

function flash(element: Element) {
  element.classList.remove('fresh')
  void (element as HTMLElement).offsetWidth
  element.classList.add('fresh')
}

async function waiting(from: Device, to: Device): Promise<Op[]> {
  const known = to.mesh.version()
  return (await from.store.list()).filter((op) => op.nodeId === from.id && isMissingFrom(op, known))
}

function drawDevice(device: Device, index: number) {
  const list = byId(`list-${index}`)
  for (const [id, product] of rowsOf(device)) {
    let row = list.querySelector<HTMLLIElement>(`li[data-id="${id}"]`)
    const isNew = !row
    if (!row) {
      row = drawRow(device, id)
      list.append(row)
    }
    row.querySelector('.p-name')!.textContent = product.name
    const quantity = row.querySelector('.p-qty')!
    const order = row.querySelector('input')!
    if (quantity.textContent !== String(product.quantity)) {
      quantity.textContent = String(product.quantity)
      if (!isNew) flash(quantity)
    }
    if (order.checked !== Boolean(product.order)) {
      order.checked = Boolean(product.order)
      if (!isNew) flash(order.parentElement!)
    }
  }
}

const clock = new Intl.DateTimeFormat(lang === 'fr' ? 'fr' : 'en-GB', { hour: '2-digit', minute: '2-digit', second: '2-digit' })

function wording(op: Op, name: string) {
  const { quantity, order, name: created } = op.fields as Partial<Product>
  if (created) return say(`${created}: added, quantity ${quantity}`, `${created} : ajouté, quantité ${quantity}`)
  if (quantity !== undefined) return say(`${name}: quantity ${quantity}`, `${name} : quantité ${quantity}`)
  return order ? say(`${name}: to order`, `${name} : à commander`) : say(`${name}: no longer to order`, `${name} : plus à commander`)
}

async function drawJournal(pending: Op[][]) {
  const late = new Set(pending.flat().map((op) => op.id))
  const all = new Map<string, Op>()
  for (const device of devices) for (const op of await device.store.list()) all.set(op.id, op)
  const ops = [...all.values()].sort((a, b) => b.hlc.wall - a.hlc.wall || b.hlc.counter - a.hlc.counter)
  const body = byId('journal')
  body.replaceChildren(
    ...ops.slice(0, 6).map((op) => {
      const place = devices.findIndex((device) => device.id === op.nodeId)
      const name = (devices[place].products.row(ENTITY, op.entityId) as unknown as Product).name
      const isLate = late.has(op.id)
      const state = make('td', {
        textContent: isLate ? say('Waiting', 'En attente') : say('Received', 'Reçu'),
        className: isLate ? 'late' : '',
      })
      return make(
        'tr',
        {},
        make('td', { textContent: clock.format(op.hlc.wall) }),
        make('td', { textContent: PLACES[place] }),
        make('td', { textContent: wording(op, name) }),
        state,
      )
    }),
  )
}

let drawing: Promise<void> = Promise.resolve()
function draw() {
  drawing = drawing.then(async () => {
    if (devices.length < 2) return
    const pending = [await waiting(devices[0], devices[1]), await waiting(devices[1], devices[0])]
    devices.forEach((device, index) => {
      drawDevice(device, index)
      const count = pending[index].length
      const state = byId(`state-${index}`)
      state.textContent =
        count === 0
          ? online
            ? say('Up to date', 'À jour')
            : say('Works alone', 'Travaille seul')
          : online
            ? say('Sending', 'Envoi en cours')
            : say(`${count} ${count > 1 ? 'changes' : 'change'} waiting`, `${count} ${count > 1 ? 'changements' : 'changement'} en attente`)
      state.classList.toggle('late', count > 0)
    })
    demo.dataset.travel = String(online && pending.flat().length > 0)
    await drawJournal(pending)
  })
  return drawing
}

function setOnline(next: boolean) {
  online = next
  const [a, b] = devices
  if (online) network.heal(a.id, b.id)
  else network.partition(a.id, b.id)
  demo.dataset.online = String(online)
  cut.textContent = online ? say('Cut the network', 'Couper le réseau') : say('Bring it back', 'Rétablir le réseau')
  byId('net').textContent = online ? say('Connected', 'Reliés') : say('Network cut', 'Réseau coupé')
  void draw()
}

async function open() {
  const shop = await newKey()
  devices = [await newDevice(network, shop, 'till', draw), await newDevice(network, shop, 'storeroom', draw)]
  const stock: [string, string, number, boolean][] = [
    ['rice', say('Rice, 25 kg bag', 'Riz, sac de 25 kg'), 12, false],
    ['oil', say('Oil, 5 L can', 'Huile, bidon de 5 L'), 7, false],
    ['soap', say('Soap, box', 'Savon, carton'), 3, true],
  ]
  // They have met before: both already hold the same stock.
  for (const [id, name, quantity, order] of stock) await devices[1].receive(await devices[0].write(id, { name, quantity, order, rank: seeded++ }))
  for (const device of devices) {
    device.mesh.start()
    await device.sync.start()
  }
  cut.disabled = false
  cut.addEventListener('click', () => setOnline(!online))
  document.querySelectorAll<HTMLFormElement>('[data-add]').forEach((form) => {
    form.addEventListener('submit', (event) => {
      event.preventDefault()
      const input = form.querySelector('input')!
      const name = input.value.trim()
      if (!name) return input.focus()
      input.value = ''
      void devices[Number(form.dataset.add)].write(crypto.randomUUID(), { name, quantity: 1, order: false, rank: Date.now() }).then(draw)
    })
  })
  await draw()
}
void open()

// ---- When two people change the same thing ----------------------------------

const NINE = Date.UTC(2027, 0, 4, 9, 0)
const hour = new Intl.DateTimeFormat(lang === 'fr' ? 'fr' : 'en-GB', { hour: '2-digit', minute: '2-digit', timeZone: 'UTC' })
type Tie = { minute: number; fields: Record<string, unknown>; clock?: number }
const TIES: Record<string, { writes: [Tie, Tie]; after?: boolean; why: string }> = {
  apart: {
    writes: [{ minute: 2, fields: { quantity: 8 } }, { minute: 5, fields: { order: true } }],
    why: say('Two different fields: both changes stay.', 'Deux champs différents : les deux changements restent.'),
  },
  same: {
    writes: [{ minute: 2, fields: { quantity: 8 } }, { minute: 5, fields: { quantity: 20 } }],
    why: say('The same field: the later change wins, on both devices.', 'Le même champ : le changement le plus récent gagne, sur les deux appareils.'),
  },
  late: {
    writes: [{ minute: 2, fields: { quantity: 8 } }, { minute: 5, fields: { quantity: 20 }, clock: -58 }],
    after: true,
    why: say(
      'The storeroom’s clock is an hour behind, but it had already received the 8. Its answer still counts as the later one.',
      'L’horloge de la réserve a une heure de retard, mais elle avait déjà reçu le 8. Sa réponse compte quand même comme la plus récente.',
    ),
  },
}
const shown = (fields: Record<string, unknown>) => {
  const parts: string[] = []
  if ('quantity' in fields) parts.push(say(`Quantity ${fields.quantity}`, `Quantité ${fields.quantity}`))
  if ('order' in fields) parts.push(fields.order ? say('To order', 'À commander') : say('Not to order', 'Rien à commander'))
  return parts.join('\n')
}

async function tie(kind: string) {
  const { writes, after, why } = TIES[kind]
  const sides = await Promise.all(
    writes.map(async (write, i) => {
      const products = new MemoryProjection()
      await products.upsert(ENTITY, 'rice', { quantity: 12, order: false })
      const time = NINE + (write.clock ?? write.minute) * 60_000
      const log = new OpLog(new MemoryOpStore(), `device-${i}`, { newId: () => `op-${i}`, now: () => time })
      await log.init()
      return { products, log, time, fields: write.fields }
    }),
  )
  const [first, second] = sides
  const record = (side: (typeof sides)[number]) =>
    side.products.upsert(ENTITY, 'rice', side.fields).then(() => side.log.record({ entity: ENTITY, entityId: 'rice', kind: 'upsert', fields: side.fields }))
  const one = await record(first)
  if (after) await second.log.applyRemote(one, second.products)
  const two = await record(second)
  if (!after) await second.log.applyRemote(one, second.products)
  await first.log.applyRemote(two, first.products)
  sides.forEach((side, i) => {
    byId(`tie-time-${i}`).textContent = hour.format(side.time)
    byId(`tie-${i}`).textContent = shown(side.fields)
  })
  const ends = sides.map((side) => shown(side.products.row(ENTITY, 'rice')!))
  byId('tie-end').textContent = ends[0] === ends[1] ? ends[0] : ends.join(' / ')
  byId('tie-why').textContent = why
}

// ---- Who may come in --------------------------------------------------------

async function guests() {
  const now = Math.floor(Date.now() / 1000)
  const [shop, other, till, lost] = await Promise.all([newKey(), newKey(), newKey(), newKey()])
  const cards = {
    member: { peer: till, signed: await card(shop, till.id, 'till') },
    expired: { peer: till, signed: await card(shop, till.id, 'till', now - 3600) },
    stranger: { peer: till, signed: await card(other, till.id, 'till') },
    lost: { peer: lost, signed: await card(shop, lost.id, 'phone') },
  }
  const anchors: TrustAnchors = { orgKeys: new Map([[SHOP, shop.id]]), superPeerKey: null, revokedNodeKeys: new Set([lost.id]) }
  const why: Record<string, string> = {
    member: say('The card is signed by the shop and still valid.', 'La carte est signée par la boutique et encore valable.'),
    expired: say('The card is out of date.', 'La carte n’est plus valable.'),
    stranger: say('The card is signed by someone the shop does not know.', 'La carte est signée par quelqu’un que la boutique ne connaît pas.'),
    lost: say('The shop has struck this phone off.', 'La boutique a rayé ce téléphone.'),
  }
  return async (kind: string) => {
    const { peer, signed } = cards[kind as keyof typeof cards]
    const verdict = await verifyMembership(signed, { peerId: peer.id, anchors, myOrgIds: [SHOP], now })
    byId('verdict').dataset.ok = String(verdict.ok)
    byId('verdict').replaceChildren(
      make('b', { textContent: verdict.ok ? say('Comes in', 'Il entre') : say('Stays out', 'Il reste dehors') }),
      make('p', { textContent: why[kind] }),
      make('code', { textContent: JSON.stringify(verdict.ok ? { ok: true, orgIds: verdict.orgIds } : { ok: false, reason: verdict.reason }) }),
    )
  }
}

/** Buttons of which one stays pressed. */
function choice(name: string, act: (kind: string) => unknown) {
  const all = [...document.querySelectorAll<HTMLElement>(`[data-${name}]`)]
  const go = (button: HTMLElement) => {
    for (const each of all) each.setAttribute('aria-pressed', String(each === button))
    void act(button.dataset[name]!)
  }
  for (const button of all) button.addEventListener('click', () => go(button))
  go(all[0])
}
choice('tie', tie)
void guests().then((ask) => choice('guest', ask))

/** Tabs that answer to the mouse and to the arrow keys. */
function tabs(name: string) {
  const all = [...document.querySelectorAll<HTMLElement>(`[role="tab"][data-${name}]`)]
  const go = (chosen: number, focus = false) => {
    all.forEach((tab, i) => {
      tab.setAttribute('aria-selected', String(i === chosen))
      tab.tabIndex = i === chosen ? 0 : -1
      byId(`${name}-${tab.dataset[name]}`).hidden = i !== chosen
    })
    if (focus) all[chosen].focus()
  }
  all.forEach((tab, i) => {
    tab.addEventListener('click', () => go(i))
    tab.addEventListener('keydown', (event) => {
      const step = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0
      if (step) go((i + step + all.length) % all.length, true)
    })
  })
  go(0)
}
tabs('install')

document.querySelector('[data-theme-toggle]')?.addEventListener('click', () => {
  const theme = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark'
  document.documentElement.dataset.theme = theme
  try {
    localStorage.setItem('starlight-theme', theme)
  } catch {
    // Without storage, the choice holds for this page only.
  }
})
