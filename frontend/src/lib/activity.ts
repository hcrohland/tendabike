import { mapableState } from "./mapable.svelte";
import { myfetch } from "./utils";
import type { StoredActivity } from "./csvimport";

export class Activity {
  id: string;
  /// The athlete
  user_id: number;
  /// The activity type
  what: number;
  /// This name of the activity.
  name: string;
  /// Start time
  start: Date;
  /// The stored UTC offset in seconds east of UTC, retained from the wire
  /// start (which carries it in its RFC-3339 suffix). The value import's
  /// minute-match rule reads the wall clock in the stored offset, so the
  /// offset must survive the client class.
  utc_offset: number;
  /// Which gear did she use?
  gear?: number;
  count: number = 1;
  climb?: number;
  descend?: number;
  distance?: number;
  time?: number;
  duration?: number;
  energy?: number;
  device_name?: string;

  constructor(data: any) {
    this.id = data.id;
    this.user_id = data.user_id;
    this.what = data.what;
    this.name = data.name;
    this.start = new Date(data.start);
    // The wire start carries the stored offset in its RFC-3339 suffix; an
    // instance clone (the update path) carries it as the field.
    this.utc_offset =
      typeof data.start === "string"
        ? offsetSeconds(data.start)
        : (data.utc_offset ?? 0);
    this.gear = number_or_undefined(data.gear);
    this.climb = number_or_undefined(data.climb);
    this.descend = number_or_undefined(data.descend);
    this.distance = number_or_undefined(data.distance);
    this.time = number_or_undefined(data.time);
    this.duration = number_or_undefined(data.duration);
    this.energy = number_or_undefined(data.energy);
    this.device_name = data.device_name;
  }

  /// The ride editor's update door: the unified vec-based update lane —
  /// a single-ride edit is a one-item vec, the id rides inside the item.
  async update() {
    let a = new Activity(this);
    return await myfetch("/api/activ", "PUT", [a]);
  }
}

/// The UTC offset an RFC-3339 start carries, in seconds east of UTC.
function offsetSeconds(start: string): number {
  const m = /([Z+-])(\d{2}):?(\d{2})?$/.exec(start);
  if (!m || m[1] === "Z") return 0;
  const sign = m[1] === "-" ? -1 : 1;
  return sign * (Number(m[2]) * 3600 + Number(m[3] ?? 0) * 60);
}

function number_or_undefined(e: any) {
  let res = parseInt(e);
  return Number.isNaN(res) ? undefined : res;
}
export const activities = mapableState("id", (a) => new Activity(a));

/// The commit of a value import: the N matched activities as full objects —
/// each composed from the client's state, the stored activity with the
/// mapped CSV values written in — go to the unified update lane,
/// `PUT /api/activ`, the standard 204 write contract. The handler merges
/// nothing: the updated activities arrive on the executor's stream frame,
/// the client's single path into entity state.
export function importValues(activities: StoredActivity[]) {
  return myfetch("/api/activ", "PUT", activities);
}
