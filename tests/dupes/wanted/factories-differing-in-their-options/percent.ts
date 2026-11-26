// @__NO_SIDE_EFFECTS__
export function _percent<T extends fields.TextFormat>(
  Class: util.FieldClass<T>,
  params?: string | TextFormatParams
): T {
  return new Class({
    type: "string",
    check: "string_format",
    abort: false,
    format: "percent",
    ...util.normalizeParams(params),
  });
}
