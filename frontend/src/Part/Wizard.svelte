<script lang="ts">
  import { Input, ButtonGroup } from "flowbite-svelte";
  import {
    types,
    Type,
    localizeGroupName,
    type Position,
  } from "../lib/types.svelte";
  import { Attachment } from "../lib/attachment";
  import { type Map, filterValues } from "../lib/mapable.svelte";
  import Card from "../Widgets/Card.svelte";
  import NeutralButton from "../Widgets/NeutralButton.svelte";
  import Switch from "../Widgets/Switch.svelte";
  import { Part } from "../lib/part";
  import { m } from "../../paraglide/messages";

  let { gear, attachees }: { gear: Part; attachees: Attachment[] } = $props();

  type Group = {
    group: string;
    enabled: boolean;
    types: Type[];
    vendor: string;
    model: string;
  };

  function groupBy(xs: Type[]) {
    return xs.reduce((rv: Map<Group>, x) => {
      if (x.group) {
        (rv[x.group] = rv[x.group] || {
          types: [],
          group: x.group,
        }).types.push(x);
      }
      return rv;
    }, {});
  }

  function groupAvailable(group: Group) {
    let res = true;
    group.types.forEach((t) => {
      if (
        attachees.find((a) => {
          return a.what == t.id;
        })
      ) {
        res = false;
      }
    });
    return res;
  }

  let allgroups = Object.values(
    groupBy(
      filterValues(types, (t) => t.group != undefined && t.main == gear.what),
    ),
  );

  let groups = $state(allgroups.filter(groupAvailable));

  let disabled = $state(true);

  $effect(() => {
    disabled = !groups.reduce((r: boolean, v: Group) => {
      return r && (!v.enabled || (v.enabled && v.vendor != ""));
    }, true);
  });

  async function attachPart(part: Part | void, position: Position) {
    if (!part) throw "Wizard: part create failed";
    await part.attach(part.purchase, true, gear.id!, position);
  }

  async function installPart(newpart: Part, position: Position) {
    disabled = true;
    await newpart.create().then((p) => attachPart(p, position));
  }

  function setGroup(g: Group) {
    if (!g.enabled) return;

    let p: Part = new Part(gear);

    p.id = undefined;
    p.name = g.vendor + " " + g.model;
    p.vendor = g.vendor;
    p.model = g.model;
    g.types.forEach((t) => {
      p.what = t.id;
      // every registry type declares its slots; the fallback is the single
      // slot
      const slots: Position[] =
        t.positions.length > 0 ? t.positions : ["single"];
      slots.forEach((pos) => {
        installPart(p, pos);
      });
    });
  }

  let show_button = $state(allgroups.length !== groups.length);

  $effect(() => {
    show_button = allgroups.length !== groups.length;
  });

  function save() {
    groups.forEach((g) => {
      if (g.enabled) setGroup(g);
    });
  }
</script>

{#if !gear.disposed_at && groups.length > 0}
  <div>
    {#if show_button}
      <NeutralButton class="mt-8" onclick={() => (show_button = false)}>
        {m.wizard_add_more_groups()}
      </NeutralButton>
    {:else}
      <p class="mb-2 text-sm font-semibold">
        {m.wizard_add_groups()}
      </p>
      <div class="flex flex-col gap-1 sm:gap-2">
        {#each groups as g}
          <Card color="secondary">
            <div class="flex items-center gap-2 p-1 sm:p-2">
              <Switch bind:checked={g.enabled}>
                {localizeGroupName(g.group)}:
              </Switch>
              <div class="flex-1">
                <ButtonGroup>
                  <Input
                    type="text"
                    bind:value={g.vendor}
                    placeholder={m.partform_brand()}
                    disabled={!g.enabled}
                  />
                  <Input
                    type="text"
                    bind:value={g.model}
                    placeholder={m.partform_model()}
                    disabled={!g.enabled}
                  />
                </ButtonGroup>
              </div>
            </div>
          </Card>
        {/each}
      </div>
      <NeutralButton {disabled} class="mt-2" onclick={save}>
        {m.action_set()}
      </NeutralButton>
    {/if}
  </div>
{/if}
