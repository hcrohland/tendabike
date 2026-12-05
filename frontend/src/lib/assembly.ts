/* The assembly tree: the mount structure derived from the flat attachment
 * rows and the type registry — no stored hook per row.
 *
 * The parent of a row is the row on the same gear whose type is in the
 * child type's hook list and whose slot equals the child's slot, or is
 * single: a front/rear parent admits only the same slot below it (the
 * position lock), a single parent lets the child choose from its declared
 * set. */
import { type Attachment } from "./attachment";
import { by, filterValues } from "./mapable.svelte";
import { types, type Position, type Type } from "./types.svelte";

export interface TreeNode {
  attachments: Attachment[];
  type: Type;
  position?: Position;
  children: TreeNode[];
}

/**
 * The children of a parent row (a parent type at a slot) in the assembly:
 * for every type in the registry that hooks the parent type, the rows of
 * that type at each slot the parent admits — a positioned parent admits
 * only its own slot, a single parent admits the child's whole declared set.
 * The rows are the flat gear rows; the derivation reads the type registry
 * and the slots, nothing stored per row.
 */
export function buildAssemblyTree(
  parent: Type,
  parentPosition: Position | null,
  attachees: Attachment[],
): TreeNode[] {
  const typeList = filterValues(types, (t: Type) =>
    t.hooks.includes(parent.id),
  ).sort((a: Type, b: Type) => a.order - b.order);

  const nodes: TreeNode[] = [];
  for (const type of typeList) {
    // every registry type declares its slots; the fallback is the single slot
    const slots: Position[] =
      type.positions.length > 0 ? type.positions : ["single"];
    for (const pos of slots) {
      // the position lock: a front/rear parent admits only the same slot
      if (
        parentPosition != null &&
        parentPosition != "single" &&
        pos != parentPosition
      ) {
        continue;
      }
      const attachments = attachees
        .filter((a: Attachment) => a.what == type.id && a.position == pos)
        .sort(by("attached"));
      if (attachments.length > 0) {
        nodes.push({
          attachments,
          type,
          position: pos,
          children: buildAssemblyTree(type, pos, attachees),
        });
      }
    }
  }
  return nodes;
}
