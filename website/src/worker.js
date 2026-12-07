function parseByteRange(rangeHeader, total) {
  const m = /^bytes=(\d*)-(\d*)$/i.exec(rangeHeader.trim());
  if (!m) return null;
  const [, startStr, endStr] = m;
  if (!startStr && !endStr) return null;

  let start;
  let end;
  if (!startStr) {
    const suffix = Number(endStr);
    if (!Number.isFinite(suffix) || suffix <= 0) return null;
    start = Math.max(0, total - suffix);
    end = total - 1;
  } else {
    start = Number(startStr);
    end = endStr ? Math.min(Number(endStr), total - 1) : total - 1;
  }

  if (!Number.isFinite(start) || !Number.isFinite(end) || start < 0 || start >= total || start > end) {
    return null;
  }
  return { start, end };
}

function buildHeaders(assetRes, extra = {}) {
  const headers = new Headers();
  const etag = assetRes.headers.get("etag");
  if (etag) headers.set("etag", etag);
  headers.set("content-type", assetRes.headers.get("content-type") || "application/octet-stream");
  headers.set("accept-ranges", "bytes");
  headers.set("cache-control", "public, max-age=3600");
  headers.set("cross-origin-opener-policy", "same-origin");
  headers.set("cross-origin-embedder-policy", "require-corp");
  headers.set("cross-origin-resource-policy", "same-origin");
  for (const [k, v] of Object.entries(extra)) {
    headers.set(k, v);
  }
  return headers;
}

export default {
  async fetch(request, env) {
    if (request.method !== "GET" && request.method !== "HEAD") {
      return env.ASSETS.fetch(request);
    }

    // Fetch full static asset without forwarding Range (Workers Static Assets ignores Range)
    const assetRes = await env.ASSETS.fetch(new Request(request.url, { method: "GET" }));
    if (!assetRes.ok) {
      return assetRes;
    }

    const rangeHeader = request.headers.get("range");
    if (!rangeHeader) {
      const headers = buildHeaders(assetRes);
      const len = assetRes.headers.get("content-length");
      if (len) headers.set("content-length", len);
      return new Response(request.method === "HEAD" ? null : assetRes.body, {
        status: 200,
        headers,
      });
    }

    const buf = await assetRes.arrayBuffer();
    const total = buf.byteLength;
    const range = parseByteRange(rangeHeader, total);
    if (!range) {
      return new Response(null, {
        status: 416,
        headers: buildHeaders(assetRes, {
          "content-range": `bytes */${total}`,
        }),
      });
    }

    const { start, end } = range;
    const slice = buf.slice(start, end + 1);
    const headers = buildHeaders(assetRes, {
      "content-range": `bytes ${start}-${end}/${total}`,
      "content-length": String(slice.byteLength),
    });

    return new Response(request.method === "HEAD" ? null : slice, {
      status: 206,
      headers,
    });
  },
};
