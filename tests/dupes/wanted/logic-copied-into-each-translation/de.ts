// Every translation repeats the logic that works out the expected and
// received types, so changing how a type is named means editing each one.

const messages: () => errors.ErrorMap = () => {
  const TypeNames: { [k in errors.ExpectedType | (string & {})]?: string } = {
    number: "Zahl",
    array: "Liste",
  };

  return (issue) => {
    switch (issue.code) {
      case "invalid_type": {
        const expected = TypeNames[issue.expected] ?? issue.expected;
        const receivedType = util.parsedType(issue.input);
        const received = TypeNames[receivedType] ?? receivedType;
        if (/^[A-Z]/.test(issue.expected)) {
          return `Ungültige Eingabe: erwartet instanceof ${issue.expected}, erhalten ${received}`;
        }
        return `Ungültige Eingabe: erwartet ${expected}, erhalten ${received}`;
      }
      default:
        return `Ungültige Eingabe`;
    }
  };
};
