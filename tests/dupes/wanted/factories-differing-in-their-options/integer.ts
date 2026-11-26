// Zod keeps one exported factory per format so bundlers can drop the unused
// ones, a deliberate trade-off. The same construction is still written out
// once per format, and a small factory-maker could generate them, so it is
// reported and left to the reader to judge.

// @__NO_SIDE_EFFECTS__
export function _int<T extends fields.NumberFormat>(
  Class: util.FieldClass<T>,
  params?: string | NumberFormatParams
): T {
  return new Class({
    type: "number",
    check: "number_format",
    abort: false,
    format: "safeint",
    ...util.normalizeParams(params),
  });
}
