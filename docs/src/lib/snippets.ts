/** The code of the home page. `<i>` marks a keyword or a command, `<u>` a string. */
export const DATABASE = `<i>import</i> { createOpLog } <i>from</i> <u>'@streamline-pulse/creeba-oplog-prisma'</u>

<i>const</i> { client, oplog, projection, onLocalOp } = createOpLog(prisma, {
  nodeId,
  syncable: [
    { model: <u>'products'</u>, entity: <u>'Products'</u>, orgField: <u>'shopId'</u> },
  ],
})

onLocalOp((op) =&gt; sync.broadcast(op))
sync.on(<u>'data'</u>, (op) =&gt; oplog.applyRemote(op, projection))`

export const INSTALL = [
  {
    id: 'bun',
    en: 'Bun or Node',
    fr: 'Bun ou Node',
    html: `<i>bun add</i> @streamline-pulse/creeba-core @streamline-pulse/creeba-iroh-mdns

<i>import</i> { CreebaSync } <i>from</i> <u>'@streamline-pulse/creeba-core'</u>
<i>import</i> { IrohMdnsTransport } <i>from</i> <u>'@streamline-pulse/creeba-iroh-mdns'</u>

<i>const</i> sync = <i>new</i> CreebaSync({
  transport: <i>new</i> IrohMdnsTransport(),
  identity: { userId: <u>'till'</u> },
  topic: <u>'my-shop'</u>,
})

sync.on(<u>'data'</u>, (message) =&gt; save(message))
<i>await</i> sync.start()
sync.broadcast({ product: <u>'rice'</u>, quantity: 11 })`,
  },
  {
    id: 'rust',
    en: 'Rust',
    fr: 'Rust',
    html: `<i>cargo add</i> creeba-core creeba-iroh serde_json
<i>cargo add</i> tokio --features full

<i>use</i> std::sync::Arc;
<i>use</i> creeba_core::{CreebaSync, Identity};
<i>use</i> creeba_iroh::{IrohOptions, IrohTransport};

<i>let</i> transport = IrohTransport::new(IrohOptions::default());
<i>let</i> sync = CreebaSync::new(Arc::new(transport), Identity::new(<u>"till"</u>), <u>"my-shop"</u>);

<i>let mut</i> events = sync.subscribe();
sync.start().<i>await</i>?;
sync.broadcast(serde_json::json!({ <u>"product"</u>: <u>"rice"</u>, <u>"quantity"</u>: 11 }));`,
  },
  {
    id: 'expo',
    en: 'Expo (iOS, Android)',
    fr: 'Expo (iOS, Android)',
    html: `<i>import</i> { CreebaSync } <i>from</i> <u>'@streamline-pulse/creeba-core'</u>
<i>import</i> { IrohExpoTransport } <i>from</i> <u>'@streamline-pulse/creeba-expo'</u>

<i>const</i> sync = <i>new</i> CreebaSync({
  transport: <i>new</i> IrohExpoTransport(),
  identity: { userId: <u>'phone'</u> },
  topic: <u>'my-shop'</u>,
})
<i>await</i> sync.start()`,
  },
]
