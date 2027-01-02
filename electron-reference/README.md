# electron-reference

A mock Beekeeper-Studio-style SQL client in Electron. It has no real backend: all data is mocked. It is the **visual and interaction reference** for the quadraui SQL-client sample apps, which reproduce it in each binding:

- Rust: `quadraui/examples/common/db_client_app.rs`
- Python: `quadraui-py/python/quadraui/examples/db_client_app.py`
- Node: `quadraui-node/examples/db_client_app.ts`

`quadraui/docs/DB_CLIENT_PORT_PARITY.md` lists where each port matches or differs. When a native port looks different from this app, the gap is either a quadraui framework gap (file an issue) or a port bug.

## Run it

```
cd electron-reference
npm ci
npm start
```

This folder is not part of any published package.
