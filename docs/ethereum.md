# Ethereum connections

Archivist uses Ethereum mainnet. Each blank field under **Settings → Ethereum connections** selects a shared service. Users can replace either one independently.

| Lookup | Default | Personal setting |
| --- | --- | --- |
| Account holdings | Direct to the public EVM.NOW account index | Always keyless |
| Collection tokens | `GET https://archivist.1001.digital/evm/tokens/<contract>` | EVM.NOW API key sent directly to the token index for this session |
| Ethereum reads | `POST https://archivist.1001.digital/evm/rpc` | EVM.NOW RPC key or custom mainnet URL sent directly to that provider |

The app expands a personal RPC key into an EVM.NOW endpoint. The full URL stays in the local SQLite library in plaintext, including any credentials. Protect backups accordingly. An older profile with the original `https://ethereum-rpc.publicnode.com` default switches to the shared RPC unless that URL is explicitly configured through `ETH_RPC_URL`. You can enter the same URL again to keep using PublicNode. Other saved endpoints are preserved.

The relay runs in the website's Cloudflare Worker. Cloudflare handles the connection and the relay can see IP addresses and the contents of public chain queries. The Worker does not log request bodies, store lookup results or forward client credentials. Account lookups go directly to EVM.NOW. Local files, IPFS pin requests and wallet secrets have no role in this relay.

## Operator setup

Provision a dedicated, rate-limited EVM.NOW mainnet RPC key and a separate EVM.NOW API token with only `tokens:read`. From the repository root, enter each raw value at the corresponding Wrangler prompt. Keep them out of source, build artifacts, command arguments and logs.

```sh
wrangler secret put EVMNOW_RPC_KEY
wrangler secret put EVMNOW_API_KEY
wrangler secret list
```

Deploy the [Worker](website.md) and check both routes. The RPC result should be `0x1`. The collection request should return token data.

```sh
curl -fsS https://archivist.1001.digital/evm/rpc \
  -H 'Content-Type: application/json' \
  --data '{"jsonrpc":"2.0","id":1,"method":"eth_chainId","params":[]}'
curl -fsS https://archivist.1001.digital/evm/tokens/0xbc4ca0eda7647a8ab7c2061c2e118a18a936f13d \
  | jq '(.data // .) | {status, count: (.tokens | length)}'
```

## Usage controls and rotation

The relay is public. It accepts a single read request at a time for chain ID, block height, contract code, contract calls or filtered NFT transfer logs. It also accepts collection addresses with an optional numeric cursor. The Worker limits these routes together to 60 requests per 10 seconds per client IP at each edge location. This is separate from the provider's shared key limits. Requests over the edge limit receive HTTP 429. Adjust the binding in [wrangler.jsonc](../wrangler.jsonc) and redeploy to change the limit.

To rotate a key, issue a replacement for Archivist, update its Worker secret, verify the corresponding route, then revoke the old key at EVM.NOW. No app release is required. Never enable tracing of outbound URLs or authorization headers containing credentials.

To pause a service, run `wrangler secret delete EVMNOW_RPC_KEY` or `wrangler secret delete EVMNOW_API_KEY`. The affected route returns HTTP 503. Revoke a compromised credential at the provider as well. If the shared RPC is unavailable, the app can use PublicNode for that lookup. Throttling triggers backoff. An unavailable index falls back to onchain discovery. A personal RPC stays on the selected endpoint even if it fails.
