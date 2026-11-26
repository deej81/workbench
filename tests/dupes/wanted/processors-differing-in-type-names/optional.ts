// Two processors that differ only in their types, so one generic function
// would do.

export const optionalProcessor: Processor<schemas.Optional> = (schema, ctx, _json, params) => {
  const def = schema.def as schemas.OptionalDef;
  processSchema(def.innerType, ctx as any, params);
  const seen = ctx.seen.get(schema)!;
  seen.ref = def.innerType;
};
