import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import worker from "./worker.mjs";

const origin = "https://archivist.1001.digital";
const contract = "0x" + "12".repeat(20);
const tokens = "/evm/tokens/" + contract;
const rpc = "/evm/rpc";
const ip = "192.0.2.1";
const transfer = "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef";
const multi = [
  "0xc3d58168c5ae7397731d063d5bbf3d657854427343f4c083240f7aacaa2d0f62",
  "0x4a39dc06d4c0dbc64b70af90fd698a233a518aa5d07e595d983b8c0526c8f7fb",
];
const env = {
  EVMNOW_RPC_KEY: "evmnow_" + "x".repeat(32),
  EVMNOW_API_KEY: "test-discovery",
  EVM_LIMITER: { limit: async () => ({ success: true }) },
};
const call = (method, params = []) => ({ jsonrpc: "2.0", id: 1, method, params });
const chain = call("eth_chainId");

function send(path, body, overrides = {}, headers = {}) {
  const request = new Request(origin + path, {
    method: body === undefined ? "GET" : "POST",
    body: typeof body === "string" ? body : JSON.stringify(body),
    headers: {
      "CF-Connecting-IP": ip, "Content-Type": "application/json", "X-API-Key": "caller",
      Authorization: "Bearer caller", Cookie: "client=1", ...headers,
    },
  });
  return worker.fetch(request, { ...env, ...overrides });
}

function upstream(t, result = () => Response.json({ jsonrpc: "2.0", id: 1, result: "0x1" })) {
  return t.mock.method(globalThis, "fetch", async (input, init) => {
    const req = new Request(input, init);
    assert.equal(req.redirect, "manual");
    assert.equal(req.headers.has("authorization"), false);
    assert.equal(req.headers.has("cookie"), false);
    return result(req);
  });
}

test("both relay routes run before static assets and use the configured limiter", () => {
  const config = JSON.parse(readFileSync(new URL("../../wrangler.jsonc", import.meta.url)));
  assert.ok(config.assets.run_worker_first.includes("/evm/*"));
  assert.ok(config.ratelimits.some(binding => binding.name === "EVM_LIMITER"));
});

test("only Archivist's read calls reach the dedicated mainnet host", async t => {
  const sent = [];
  const block = { fromBlock: "0x1", toBlock: "0x186a0" };
  const owner = "0x" + "0".repeat(24) + contract.slice(2);
  const calls = [
    chain, call("eth_blockNumber"), call("eth_getCode", [contract, "0x123"]),
    call("eth_getCode", [contract, "latest"]),
    call("eth_call", [{ to: contract, data: "0x06fdde03" }, "latest"]),
    call("eth_getLogs", [{ ...block, address: contract, topics: [transfer] }]),
    call("eth_getLogs", [{ ...block, address: contract, topics: [multi] }]),
    call("eth_getLogs", [{ ...block, toBlock: "0x4c4b40", topics: [transfer, null, owner] }]),
    call("eth_getLogs", [{ ...block, topics: [multi, null, null, owner] }]),
  ];
  upstream(t, async req => {
    assert.equal(req.url, "https://rpc.evm.now/k/" + env.EVMNOW_RPC_KEY);
    assert.equal(req.method, "POST");
    assert.equal(req.headers.get("x-api-key"), null);
    sent.push(await req.json());
    return Response.json({ jsonrpc: "2.0", id: 1, result: "0x1" }, { headers: { "Set-Cookie": "upstream=1" } });
  });
  for (const body of calls) {
    const response = await send(rpc, body, { EVMNOW_API_KEY: undefined });
    assert.equal(response.status, 200, body.method);
    assert.equal((await response.json()).result, "0x1");
    assert.equal(response.headers.has("set-cookie"), false);
    assert.match(response.headers.get("cache-control"), /no-store/);
  }
  assert.deepEqual(sent, calls);
});

test("only a collection address and decimal pagination cursor reach the index", async t => {
  const cursor = "9".repeat(77);
  upstream(t, req => {
    assert.equal(req.url, "https://api.evm.now/tokens/" + contract + "?cursor=" + cursor);
    assert.equal(req.method, "GET");
    assert.equal(req.headers.get("x-api-key"), env.EVMNOW_API_KEY);
    return Response.json({ status: "done", tokens: [] });
  });
  const reply = await send(tokens + "?cursor=" + cursor, undefined, { EVMNOW_RPC_KEY: undefined });
  assert.equal(reply.status, 200);
  assert.deepEqual((await reply.json()).tokens, []);
});

test("invalid paths, methods, unbounded log requests and batches never reach a provider", async t => {
  const fetch = upstream(t);
  for (const path of ["/evm", "/evm/other", "/evm/tokens/no", tokens + "/1", tokens + "?cursor=a",
    tokens + "?cursor=0&cursor=1", tokens + "?pageSize=500", tokens + "?cursor=1&host=other"]) {
    assert.ok([400, 404].includes((await send(path)).status), path);
  }
  for (const data of ["{", [chain], null, { ...chain, id: "x" }, call("eth_sendRawTransaction"),
    call("eth_getLogs", [{}]), call("eth_getLogs", [{ fromBlock: "0x0", toBlock: "0x1", topics: [transfer] }]),
    call("eth_getLogs", [{ fromBlock: "0x0", toBlock: "0x186a0", address: contract, topics: [transfer] }]),
    call("eth_call", [{ to: contract, data: "0x06fdde03", value: "0x01" }, "latest"]),
    call("eth_call", [{ to: contract, data: "0x06fdde03" }, "latest", {}])]) {
    assert.equal((await send(rpc, data)).status, 400, JSON.stringify(data));
  }
  assert.equal((await send(rpc)).status, 405);
  assert.equal((await send(tokens, chain)).status, 405);
  assert.equal((await send(rpc + "?other=1", chain)).status, 400);
  assert.equal((await send(rpc, chain, {}, { "Content-Type": "text/plain" })).status, 415);
  assert.equal((await send(rpc, " ".repeat(128 * 1024 + 1))).status, 413);
  assert.equal(fetch.mock.callCount(), 0);
});

test("disabled keys and rate limits fail closed without outbound requests", async t => {
  const fetch = upstream(t);
  for (const [path, body, key] of [[rpc, chain, "EVMNOW_RPC_KEY"], [tokens, undefined, "EVMNOW_API_KEY"]]) {
    assert.equal((await send(path, body, { [key]: "" })).status, 503);
    assert.equal((await send(path, body, { EVM_LIMITER: undefined })).status, 503);
    const limited = await send(path, body, { EVM_LIMITER: {
      async limit({ key }) { assert.equal(key, ip); return { success: false }; },
    } });
    assert.equal(limited.status, 429);
    assert.equal(limited.headers.get("retry-after"), "10");
  }
  assert.equal(fetch.mock.callCount(), 0);
});

test("redirects, upstream failures and exceptions cannot reveal credentials", async t => {
  const secret = env.EVMNOW_RPC_KEY;
  const url = "https://rpc.evm.now/k/" + secret;
  let mode;
  upstream(t, () => {
    if (mode === "redirect") return Response.redirect(url);
    if (mode === "exception") throw new Error(url);
    if (mode === "html") return new Response(url);
    return new Response(secret, { status: 429, headers: { Location: url, "Retry-After": "3" } });
  });
  for (mode of ["redirect", "exception", "html", "limited"]) {
    const res = await send(rpc, chain);
    assert.equal(res.status, mode === "limited" ? 429 : 502);
    if (mode === "limited") assert.equal(res.headers.get("retry-after"), "3");
    assert.equal(res.headers.has("location"), false);
    assert.equal((await res.text()).includes(secret), false);
  }
});
