import { getUser, setUser } from "./user.svelte";
import { error } from "./notification.svelte";
import { getShop } from "./shop.svelte";

export const DAY = 24 * 60 * 60 * 1000;
export const maxDate = new Date("2999-12-31");

export function roundTime(date: Date) {
  date.setMinutes(Math.floor(date.getMinutes() / 15) * 15);
  date.setSeconds(0);
  date.setMilliseconds(0);
  return date;
}

export function get_days(start: Date, end = new Date()) {
  return Math.floor((end.getTime() - start.getTime()) / DAY);
}

export function fmtDate(date: Date | undefined) {
  return date ? date.toLocaleDateString(navigator.language) : "never";
}

export function fmtDateTime(date: Date) {
  return `${date.toLocaleDateString()} ${date.toLocaleTimeString()}`;
}

export function fmtRange(start: Date, end: Date | undefined) {
  let res = fmtDate(start);
  if (end && end < maxDate) res += " - " + fmtDate(end);
  return res;
}

export function fmtSeconds(sec_num = 0) {
  let secs = Math.abs(sec_num);
  let hours = Math.floor(Math.abs(sec_num) / 3600);
  let minutes: number | string = Math.floor((secs % 3600) / 60);
  if (minutes < 10) {
    minutes = "0" + minutes;
  }
  return (sec_num < 0 ? "-" : "") + hours + ":" + minutes;
}

/**
 * The "H:MM" format of a metric-door hours value (a float): the multiplication
 * recovers the whole seconds the hours were converted from — its error is far
 * below the 0.5 rounding threshold — so fmtSeconds truncates exactly as it
 * does on raw seconds. A naive `fmtSeconds(hours * 3600)` would flip the
 * truncation on values like 3900 s.
 */
export function fmtHours(hours = 0) {
  return fmtSeconds(Math.round(hours * 3600));
}

export function fmtNumber(number: number | undefined) {
  return (number || 0).toLocaleString(navigator.language);
}

export function myfetch(url: string, method?: any, data?: any) {
  // The per-request active shop (ADR-0009): the tab's shop rides every fetch
  // as the `X-Active-Shop` header — the fetch-side projection of `getShop()`,
  // alongside the stream's `?shop=`, injected centrally so the two cannot
  // diverge.
  const headers: Record<string, string> = {};
  const shop = getShop();
  if (shop) headers["X-Active-Shop"] = String(shop.id);
  let option: RequestInit | undefined;
  if (method) {
    option = {
      method: method, // *GET, POST, PUT, DELETE, etc.
      credentials: "include", // include, *same-origin, omit
      headers: {
        "Content-Type": "application/json",
        ...headers,
      },
      body: JSON.stringify(data), // body data type must match "Content-Type" header
    };
  } else if (Object.keys(headers).length > 0) {
    option = { headers };
  }
  return fetch(url, option).then(checkStatus);
}

export function checkStatus(response: Response) {
  if (response.ok) {
    // Handle NO_CONTENT responses that have no body
    if (response.status === 204) {
      return Promise.resolve(null);
    }
    return response.json();
  }

  if (response.status === 401) {
    // The content pages are public: a 401 there is the expected anonymous
    // state, not a reason to bounce the visitor (same skip-list as the
    // layout's anonymous redirect).
    const onContentPage =
      window.location.pathname === "/about" ||
      window.location.pathname.startsWith("/about/") ||
      window.location.pathname === "/data-protection";
    if (!onContentPage) {
      window.location.href =
        "/about?path=" +
        encodeURIComponent(window.location.pathname + window.location.search);
    }
    if (getUser() == undefined) return;
    setUser(undefined);
  }

  return response.text().then((text) => {
    return Promise.reject(text);
  });
}

export function handleError(e: unknown) {
  error(e instanceof Error ? e.message : String(e));
}

export const icons = new Map([
  [1, "flaticon-mountain-bike"],
  [301, "flaticon-run"],
  [302, "flaticon-snow"],
  [303, "flaticon-ski"],
]);
