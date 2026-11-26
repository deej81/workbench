// Translations of one table share its keys, but every value differs, and
// that is the point of each file.

const Sizable: Record<string, { unit: string; verb: string }> = {
  string: { unit: "caràcters", verb: "contenir" },
  file: { unit: "bytes", verb: "contenir" },
  array: { unit: "elements", verb: "contenir" },
  set: { unit: "elements", verb: "contenir" },
  map: { unit: "elements", verb: "contenir" },
};
