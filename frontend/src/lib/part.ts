/* eslint-disable @typescript-eslint/no-explicit-any -- The entity class
 * constructor takes the loose wire shape (the stream frame's JSON), the
 * same pattern as every other entity class. */
import { by, mapableState, stateValues } from "./mapable.svelte";
import { handleError, myfetch } from "./utils";
import { attachments as allAttachments, type Attachment } from "./attachment";
import { Type, types, type Position } from "./types.svelte";
import { activities as allActivities } from "./activity";

export class Part {
  id?: number;
  owner: number;
  what: number;
  name: string;
  vendor: string;
  model: string;
  purchase: Date;
  last_used: Date;
  disposed_at?: Date;
  usage: string;
  source?: string;
  shop?: number;

  constructor(data: any) {
    this.id = data.id;
    this.owner = data.owner;
    this.what = data.what;
    this.name = data.name || "";
    this.vendor = data.vendor || "";
    this.model = data.model || "";
    this.purchase = data.purchase ? new Date(data.purchase) : new Date();
    this.last_used = new Date(data.last_used);
    this.disposed_at = data.disposed_at
      ? new Date(data.disposed_at)
      : undefined;
    this.usage = data.usage;
    this.source = data.source;
    this.shop = data.shop;
  }

  /// Creates answer 201 + the created entity: the id is server-assigned and
  /// the wizard chains on it, so the response is kept. The map merge itself
  /// arrives via the stream frame (idempotent `updateMap` by id).
  async create() {
    return await myfetch("/api/part", "POST", this)
      .then((data) => new Part(data))
      .catch(handleError);
  }

  /// Non-create mutations answer 204: the change rides the stream frame, so
  /// the handler only awaits the write.
  async update() {
    return await myfetch("/api/part/" + this.id, "PUT", this).catch(
      handleError,
    );
  }

  async delete() {
    return await myfetch("/api/part/" + this.id, "DELETE").catch(handleError);
  }

  async detach(date: Date, all: boolean) {
    await new AttEvent(this.id!, date, all, 0, 0).detach();
  }

  async attach(
    date: Date,
    all: boolean,
    gear: number,
    hook: number,
    position?: Position,
  ) {
    await new AttEvent(this.id!, date, all, gear, hook, position).attach();
  }

  async dispose(date: Date, all: boolean) {
    await new DisposeEvent(this.id!, all, date).dispose();
  }

  async recover(all: boolean) {
    await new DisposeEvent(this.id!, all).recover();
  }

  type() {
    return types[this.what];
  }

  attachments(): Attachment[] {
    return stateValues(allAttachments)
      .filter((a) => a.part_id == this.id)
      .sort(by("attached"));
  }

  isGear() {
    return this.type().main == this.what;
  }

  partLink(name?: string) {
    const href = this.link();
    const label = name ?? this.name ?? "-";
    if (!href) return label;
    return (
      `<a href="${href}" style="text-decoration:none" class="text-reset">` +
      label +
      "</a>"
    );
  }

  /// Returns the part link href, or undefined if no id
  link() {
    return this.id ? `/part/${this.id}` : undefined;
  }

  /// the time of the earliest event (activity or attachment) for this part
  firstEvent(): Date | undefined {
    return this.isGear()
      ? stateValues(allActivities)
          .filter((a) => a.gear == this.id)
          .sort(by("start"))
          .at(-1)?.start
      : this.attachments().at(-1)?.attached;
  }
}

export function allGear(category: Type): Part[] {
  return stateValues(parts).filter(
    (part) => part.what == category.id && !part.disposed_at,
  );
}

export const parts = mapableState("id", (p) => new Part(p));

class AttEvent {
  part_id: number;
  time: Date;
  gear: number;
  hook: number;
  // the position for positioned types (e.g. "front"); undefined for every
  // other type — JSON.stringify drops the field, so the wire carries no
  // position key
  position?: Position;
  all: boolean;
  constructor(
    part: number,
    time: Date,
    all: boolean = true,
    gear: number = 0,
    hook: number = 0,
    position?: Position,
  ) {
    if (part == undefined) {
      console.error("part not defined: ", part);
      throw new Error("part not defined");
    }
    this.part_id = part;
    this.time = time;
    this.gear = gear;
    this.hook = hook;
    this.position = position;
    this.all = all;
  }

  async attach() {
    return await myfetch("/api/part/attach", "POST", this).catch(handleError);
  }

  async detach() {
    return await myfetch("/api/part/detach", "POST", this).catch(handleError);
  }
}

class DisposeEvent {
  part_id: number;
  time: Date;
  all: boolean;
  constructor(part: number, all: boolean, time: Date = new Date()) {
    this.part_id = part;
    this.time = time;
    this.all = all;
  }
  async dispose() {
    return await myfetch("/api/part/dispose", "POST", this).catch(handleError);
  }

  async recover() {
    return await myfetch("/api/part/recover", "POST", this).catch(handleError);
  }
}
