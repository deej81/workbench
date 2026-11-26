// One module copied into a second package, changing only the type it
// returns, so a fix to one is easily missed in the other.

import type * as core from "../core/index.js";
import { clone, mergeDefs } from "../core/util.js";
import { visit } from "../core/visit.js";
import * as forms from "./forms.js";

function withRules(side: core.Field, rules: core.FieldDef["rules"]): core.Field {
  if (!rules?.length) return side;
  const def = side.def;
  return clone(side, mergeDefs(def, { rules: [...(def.rules ?? []), ...rules] }), { parent: true });
}

function outSide(def: core.PipeDef): core.Field {
  return withRules(def.out, def.rules);
}

export function output<T extends core.Field>(field: T): forms.WebField<core.output<T>, core.output<T>> {
  return visit(field, {
    pipe: (f) => outSide(f.def),
    prefill: (f, rewritten) => (rewritten ? f.def.inner : f),
  }) as forms.WebField<core.output<T>, core.output<T>>;
}
