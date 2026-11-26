export const lazyProcessor: Processor<schemas.Lazy> = (schema, ctx, _json, params) => {
  const def = schema.def as schemas.LazyDef;
  processSchema(def.innerType, ctx as any, params);
  const seen = ctx.seen.get(schema)!;
  seen.ref = def.innerType;
};
