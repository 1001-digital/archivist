# Connect a Kubo node

Archivist always runs a bundled node. Add another node to keep a second copy on a home server, a hosted Kubo instance or another machine on your private network. You need access to the **Kubo RPC API**. A public IPFS gateway or a service that only supports the IPFS Pinning Service API cannot perform these operations.

## Add a connection

1. Open **Settings → IPFS nodes → Add node**. Give the node a name such as **Studio archive**.
2. Enter the Kubo URL. For a local node, try `http://127.0.0.1:5001`. For a hosted node, use its HTTPS address, such as `https://ipfs.example.org/private/api/v0`. The final `/api/v0` is optional. Leave credentials out of the URL.
3. Choose the authentication method your server expects. Use a dedicated credential with limited permissions.
4. Choose **Test connection** to check node identity and list pins without making changes. A successful test does not verify write permission.
5. Choose **Save node** to start syncing. An enabled node receives all current and future pins managed by this Archivist profile, including personal files and folders. Only add nodes you trust with this data. The server can see the content and the CIDs you request.

![A sample authenticated node in Archivist Settings](images/edit-node.png)

| Method | What to enter |
| --- | --- |
| None | Use this for a local node or an endpoint protected by your network. |
| Bearer | Enter just the token. Archivist adds the `Authorization: Bearer` prefix. |
| Basic | Enter the username and password separately. |
| API key | Enter the header name and key value separately. Supported names include `X-Admin-Key`, `X-API-Key`, other `X-` headers, `Api-Key`, `ApiKey` and `Admin-Key`. |

Archivist uses macOS Keychain or the desktop's Secret Service on Linux. A missing or locked keychain can prevent an authenticated connection. On Linux, make sure your desktop has a running Secret Service provider, such as GNOME Keyring. The library stores the node name, URL, authentication method, username or header name and a credential reference. After restoring the library on another machine, re-enter credentials in **Edit**.

Leave the credential blank to keep it when renaming the node. Enter a replacement to rotate it. Changing the endpoint, authentication method, Basic username or API key header requires a new entry. Editing a node leaves any unsaved Ethereum settings alone.

## Sync and removal

![A bundled node, a remote node and a disabled local node](images/nodes.png)

Settings shows the pin count for each connected node. The count includes pins created outside Archivist. **Check now** requests a fresh sync. A pending sync can mean the server allowed reads but refused an upload or pin change.

Archivist copies missing data between connected nodes, tags its own pins and leaves unrelated pins in place. Disabling a node pauses sync. **Edit → Remove node** forgets the connection and requests deletion of its stored credential. Both actions leave existing pins on that node. A request already in flight can finish. Re-enabling or reconnecting a node reconciles this profile's managed pins with the current library.

A previously configured local API appears as **Local node** after an upgrade.

## For node operators

Keep Kubo's administrative RPC port private. Use an authenticated HTTPS reverse proxy or a private network with a trusted HTTPS endpoint. For Tailscale, a [Tailscale Serve HTTPS endpoint](https://tailscale.com/kb/1312/serve) in your tailnet can forward to the node's private loopback port. Restrict who can reach the endpoint. Archivist permits plain HTTP only on loopback and refuses redirects. Enter the final URL and use a certificate trusted by the app's built-in HTTPS roots.

Kubo supports scoped Bearer and Basic credentials through [API.Authorizations](https://github.com/ipfs/kubo/blob/master/docs/config.md#apiauthorizations). Custom key headers require a proxy that understands them. Restrict each credential to the operations it needs. Even scoped pin and import access allows storage changes. Use a dedicated node or repository for separate trust boundaries.

| Operation | Kubo RPC paths |
| --- | --- |
| Test and list pins | `/api/v0/id`, `/api/v0/pin/ls` |
| Inspect, browse and read files | `/api/v0/files/stat`, `/api/v0/ls`, `/api/v0/cat` |
| Copy blocks between nodes | `/api/v0/dag/export`, `/api/v0/dag/import` |
| Sync managed pins | `/api/v0/pin/add`, `/api/v0/pin/rm` |

Allow POST requests, streamed responses and multipart uploads. If small files sync but large ones fail, check the proxy's upload limit, timeout and available disk space. See the [Kubo RPC reference](https://docs.ipfs.tech/reference/kubo/rpc/) for server behavior.
