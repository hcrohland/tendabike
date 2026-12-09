import { describe, expect, it, vi, beforeEach } from "vitest";
import { myfetch, send, checkStatus, handleError } from "./utils";
import { getUser, setUser } from "./user.svelte";
import { toastsDoor, clearToasts } from "./notification.svelte";
import { Shop, setShop } from "./shop.svelte";
import { resp, stubFetch } from "../test/helpers";

beforeEach(() => {
  clearToasts();
});

describe("myfetch", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    fetchMock = stubFetch();
  });

  it("calls fetch without options for GET", async () => {
    const body = { ok: true };
    fetchMock.mockResolvedValue(resp(body));
    const res = await myfetch("/api/test");
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(fetchMock.mock.calls[0][0]).toBe("/api/test");
    expect(fetchMock.mock.calls[0][1]).toBeUndefined();
    expect(res).toBe(body);
  });

  it("sends method, credentials, headers and JSON body for POST", async () => {
    const body = { id: 1 };
    fetchMock.mockResolvedValue(resp(body));
    const data = { name: "test" };
    await myfetch("/api/part", "POST", data);
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/part");
    expect(option.method).toBe("POST");
    expect(option.credentials).toBe("include");
    expect(option.headers).toEqual({ "Content-Type": "application/json" });
    expect(option.body).toBe(JSON.stringify(data));
  });

  it("uses the same option shape for PUT and DELETE", async () => {
    fetchMock.mockResolvedValue(resp(null, 204, true, ""));
    await myfetch("/api/part/1", "PUT", { x: 1 });
    let [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/part/1");
    expect(option.method).toBe("PUT");
    expect(option.body).toBe(JSON.stringify({ x: 1 }));

    fetchMock.mockClear();
    fetchMock.mockResolvedValue(resp(null, 204, true, ""));
    await myfetch("/api/part/1", "DELETE");
    [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/part/1");
    expect(option.method).toBe("DELETE");
  });

  it("resolves null for a 204 response", async () => {
    fetchMock.mockResolvedValue(resp(null, 204, true, ""));
    const res = await myfetch("/api/test");
    expect(res).toBeNull();
  });

  it("passes a FormData body through unstringified with no JSON content type", async () => {
    fetchMock.mockResolvedValue(resp(null, 204, true, ""));
    const form = new FormData();
    form.append("name", "note");
    await myfetch("/api/part/notes/file", "POST", form);
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/part/notes/file");
    expect(option.method).toBe("POST");
    expect(option.credentials).toBe("include");
    // The body rides through as the FormData itself — the browser sets the
    // multipart boundary, so no Content-Type is forced.
    expect(option.body).toBe(form);
    expect(option.headers["Content-Type"]).toBeUndefined();
  });
});

describe("myfetch X-Active-Shop header (ADR-0009)", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    fetchMock = stubFetch();
  });

  it("attaches the header from the tab's active shop on a GET", async () => {
    fetchMock.mockResolvedValue(resp({ ok: true }));
    setShop(new Shop({ id: 10 }));
    await myfetch("/api/user");
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/user");
    expect(option.headers).toEqual({ "X-Active-Shop": "10" });
  });

  it("attaches the header alongside the method's headers on a POST", async () => {
    fetchMock.mockResolvedValue(resp({ ok: true }));
    setShop(new Shop({ id: 10 }));
    await myfetch("/api/part", "POST", { name: "test" });
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/part");
    expect(option.headers).toEqual({
      "Content-Type": "application/json",
      "X-Active-Shop": "10",
    });
  });

  it("attaches the header to a multipart (FormData) request", async () => {
    fetchMock.mockResolvedValue(resp(null, 204, true, ""));
    setShop(new Shop({ id: 10 }));
    const form = new FormData();
    form.append("name", "note");
    await myfetch("/api/part/notes/file", "POST", form);
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/part/notes/file");
    expect(option.body).toBe(form);
    expect(option.headers).toEqual({ "X-Active-Shop": "10" });
  });

  it("omits the header when the tab has no active shop", async () => {
    fetchMock.mockResolvedValue(resp({ ok: true }));
    await myfetch("/api/user");
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/user");
    expect(option).toBeUndefined();
  });
});

describe("myfetch failure policy", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    fetchMock = stubFetch();
  });

  it("queues a toast with the server detail and still rejects", async () => {
    const text = "Something failed";
    fetchMock.mockResolvedValue(
      resp(text, 500, false, "Internal Server Error"),
    );
    await expect(myfetch("/api/test", "POST", { x: 1 })).rejects.toBe(text);
    const toasts = toastsDoor();
    expect(toasts).toHaveLength(1);
    expect(toasts[0].message).toBe(text);
  });

  it("queues no toast on success", async () => {
    fetchMock.mockResolvedValue(resp({ ok: true }));
    await myfetch("/api/test");
    expect(toastsDoor()).toHaveLength(0);
  });
});

describe("send", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    fetchMock = stubFetch();
  });

  it("resolves the parsed body on success, like myfetch", async () => {
    const body = { id: 1 };
    fetchMock.mockResolvedValue(resp(body));
    const data = { name: "test" };
    await expect(send("/api/part", "POST", data)).resolves.toBe(body);
  });

  it("resolves null for a 204 response", async () => {
    fetchMock.mockResolvedValue(resp(null, 204, true, ""));
    await expect(send("/api/test", "DELETE")).resolves.toBeNull();
  });

  it("resolves null on failure — never rejects — and toasts exactly once", async () => {
    const text = "Something failed";
    fetchMock.mockResolvedValue(
      resp(text, 500, false, "Internal Server Error"),
    );
    await expect(send("/api/test", "POST", { x: 1 })).resolves.toBeNull();
    const toasts = toastsDoor();
    expect(toasts).toHaveLength(1);
    expect(toasts[0].message).toBe(text);
  });

  it("passes a FormData body through unstringified, no forced Content-Type, shop header attached", async () => {
    fetchMock.mockResolvedValue(resp(null, 204, true, ""));
    setShop(new Shop({ id: 10 }));
    const form = new FormData();
    form.append("name", "note");
    await send("/api/part/notes/file", "POST", form);
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/part/notes/file");
    expect(option.method).toBe("POST");
    expect(option.credentials).toBe("include");
    expect(option.body).toBe(form);
    expect(option.headers["Content-Type"]).toBeUndefined();
    expect(option.headers["X-Active-Shop"]).toBe("10");
  });
});

describe("checkStatus", () => {
  it("resolves with parsed JSON for 200", async () => {
    const body = { hello: "world" };
    const result = await checkStatus(resp(body));
    expect(result).toBe(body);
  });

  it("resolves null for 204", async () => {
    const result = await checkStatus(resp(null, 204, true, ""));
    expect(result).toBeNull();
  });

  it("rejects with the response text for non-ok status", async () => {
    const text = "Something failed";
    await expect(
      checkStatus(resp(text, 500, false, "Internal Server Error")),
    ).rejects.toBe(text);
  });

  it("does not queue a toast on error (the seam's wrapper owns the toast)", async () => {
    const text = "Something failed";
    await checkStatus(resp(text, 500, false, "Bad Gateway"))!.catch(() => {});
    const toasts = toastsDoor();
    expect(toasts).toHaveLength(0);
  });

  it("handleError queues a toast with the server detail text", async () => {
    const text = "Something failed";
    await checkStatus(resp(text, 500, false, "Bad Gateway"))!.catch(
      handleError,
    );
    const toasts = toastsDoor();
    expect(toasts).toHaveLength(1);
    expect(toasts[0].message).toBe(text);
  });
});

describe("checkStatus 401", () => {
  it("clears user and rejects when user was set", async () => {
    setUser({
      id: 1,
      firstname: "A",
      name: "B",
      avatar: undefined,
      is_admin: false,
      provider: "strava",
    });
    await expect(
      checkStatus(resp("Unauthorized", 401, false, "")),
    ).rejects.toBe("Unauthorized");
    expect(getUser()).toBeUndefined();
  });

  it("resolves undefined when user was undefined", async () => {
    setUser(undefined);
    const result = await checkStatus(resp("Unauthorized", 401, false, ""));
    expect(result).toBeUndefined();
  });
});

describe("handleError", () => {
  it("queues an ephemeral toast", () => {
    handleError(new Error("boom"));
    const toasts = toastsDoor();
    expect(toasts).toHaveLength(1);
    expect(toasts[0].message).toBe("boom");
  });

  it("queues multiple concurrent errors", () => {
    handleError(new Error("first"));
    handleError(new Error("second"));
    const toasts = toastsDoor();
    expect(toasts).toHaveLength(2);
    expect(toasts[0].message).toBe("second");
    expect(toasts[1].message).toBe("first");
  });
});
