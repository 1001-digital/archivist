// Match the single-call requests in src/chain.rs and src/chain/rpc.rs.
const transfer = "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef";
const single = "0xc3d58168c5ae7397731d063d5bbf3d657854427343f4c083240f7aacaa2d0f62";
const batch = "0x4a39dc06d4c0dbc64b70af90fd698a233a518aa5d07e595d983b8c0526c8f7fb";
const maxBody = 128 * 1024;
const noCache = { "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff" };
const empty = (status, headers) => new Response(null, { status, headers: { ...noCache, ...headers } });
const isJson = message => /^application\/json(?:\s*;|$)/i.test(message.headers.get("Content-Type"));
const address = value => typeof value === "string" && /^0x[\da-fA-F]{40}$/.test(value);
const block = value => typeof value === "string" && /^0x(?:0|[1-9a-fA-F][\da-fA-F]{0,15})$/.test(value);

function exact(value, ...keys) {
  return value !== null && typeof value === "object" && !Array.isArray(value) &&
    Object.keys(value).length === keys.length && keys.every(key => Object.hasOwn(value, key));
}

function transferFilter(filter) {
  const { fromBlock, toBlock, topics } = filter ?? {};
  if (!block(fromBlock) || !block(toBlock) || !Array.isArray(topics)) return false;
  const span = BigInt(toBlock) - BigInt(fromBlock) + 1n;
  if (span < 1n) return false;
  const event = topics[0];
  const multi = Array.isArray(event) && event.length === 2 && event[0] === single && event[1] === batch;
  if (!multi && event !== transfer) return false;

  // Collection scans always specify a contract. Wider account scans must
  // constrain the indexed recipient, at topic 2 for ERC-721 or 3 for ERC-1155.
  if (exact(filter, "fromBlock", "toBlock", "topics", "address")) {
    return address(filter.address) && topics.length === 1 && span <= 100_000n;
  }
  const to = topics.at(-1);
  return exact(filter, "fromBlock", "toBlock", "topics") && span <= 5_000_000n &&
    topics.length === (multi ? 4 : 3) && topics[1] === null && (!multi || topics[2] === null) &&
    typeof to === "string" && /^0x0{24}[\da-fA-F]{40}$/.test(to);
}

function allowed(rpc) {
  if (!exact(rpc, "jsonrpc", "id", "method", "params") || rpc.jsonrpc !== "2.0" ||
      rpc.id !== 1 || !Array.isArray(rpc.params)) return false;
  const [first, second] = rpc.params;
  switch (rpc.method) {
    case "eth_chainId":
    case "eth_blockNumber":
      return rpc.params.length === 0;
    case "eth_getCode":
      return rpc.params.length === 2 && address(first) && (second === "latest" || block(second));
    case "eth_call":
      return rpc.params.length === 2 && second === "latest" && exact(first, "to", "data") &&
        address(first.to) && typeof first.data === "string" && first.data.length % 2 === 0 &&
        /^0x[\da-fA-F]{8,}$/.test(first.data);
    case "eth_getLogs":
      return rpc.params.length === 1 && transferFilter(first);
    default:
      return false;
  }
}

async function rpcBody(request) {
  if (Number(request.headers.get("Content-Length")) > maxBody) return empty(413);
  if (!request.body) return empty(400);
  const bytes = new Uint8Array(maxBody);
  let length = 0;
  try {
    for await (const chunk of request.body) {
      if (length + chunk.byteLength > maxBody) return empty(413);
      bytes.set(chunk, length);
      length += chunk.byteLength;
    }
    const rpc = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes.subarray(0, length)));
    // Reserialize so the provider sees exactly the object we validated.
    return allowed(rpc) ? JSON.stringify(rpc) : empty(400);
  } catch {
    return empty(400);
  }
}

export async function evmRequest(request, env) {
  const { pathname, search } = new URL(request.url);
  const rpc = pathname === "/evm/rpc";
  const token = /^\/evm\/tokens\/(0x[\da-fA-F]{40})$/.exec(pathname);
  if (!rpc && !token) return empty(404);
  const method = rpc ? "POST" : "GET";
  if (request.method !== method) return empty(405, { Allow: method });
  if (search && (rpc || !/^\?cursor=\d{1,78}$/.test(search))) return empty(400);
  if (rpc && !isJson(request)) return empty(415);

  const secret = rpc ? env.EVMNOW_RPC_KEY : env.EVMNOW_API_KEY;
  if (typeof secret !== "string" || !secret.trim() || (rpc && !/^[\w-]+$/.test(secret))) return empty(503);
  try {
    const key = request.headers.get("CF-Connecting-IP") || "unknown";
    const { success } = await env.EVM_LIMITER.limit({ key });
    if (success !== true) return empty(429, { "Retry-After": "10" });
  } catch {
    return empty(503);
  }

  const body = rpc ? await rpcBody(request) : undefined;
  if (body instanceof Response) return body;
  const url = rpc ? "https://rpc.evm.now/k/" + secret : "https://api.evm.now/tokens/" + token[1] + search;
  const headers = rpc ? { "Content-Type": "application/json" } : { "X-API-Key": secret };
  try {
    const upstream = await fetch(url, { method, headers, body, redirect: "manual", cache: "no-store" });
    // JSON-RPC errors use HTTP 200 too. Stream these and large log results
    // unchanged. Never expose gateway diagnostics, redirects or cookies.
    if (upstream.status === 200 && isJson(upstream) && upstream.body) {
      return new Response(upstream.body, { headers: { ...noCache, "Content-Type": "application/json" } });
    }
    await upstream.body?.cancel();
    const status = upstream.status;
    if (status === 429 || status === 503) {
      const delay = upstream.headers.get("Retry-After");
      return empty(status, { "Retry-After": /^\d+$/.test(delay) ? delay : "1" });
    }
    return empty(status >= 400 && status <= 599 ? status : 502);
  } catch {
    return empty(502);
  }
}
