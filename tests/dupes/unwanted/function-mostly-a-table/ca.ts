// A function that's mostly a table, with one line of logic shared between
// translations, is data: the table is what each file is for. The other side
// of the line is wanted/logic-copied-into-each-translation, a small table
// before a lot of shared logic.

const messages: () => errors.ErrorMap = () => {
  const Sizable: Record<string, { unit: string; verb: string }> = {
    string: { unit: "caràcters", verb: "contenir" },
    file: { unit: "bytes", verb: "contenir" },
    array: { unit: "elements", verb: "contenir" },
    set: { unit: "elements", verb: "contenir" },
    map: { unit: "elements", verb: "contenir" },
  };

  return (issue) => Sizable[issue.origin]?.unit ?? issue.origin;
};
