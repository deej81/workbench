const messages: () => errors.ErrorMap = () => {
  const TypeNames: { [k in errors.ExpectedType | (string & {})]?: string } = {
    number: "nombre",
    array: "tableau",
  };

  return (issue) => {
    switch (issue.code) {
      case "invalid_type": {
        const expected = TypeNames[issue.expected] ?? issue.expected;
        const receivedType = util.parsedType(issue.input);
        const received = TypeNames[receivedType] ?? receivedType;
        if (/^[A-Z]/.test(issue.expected)) {
          return `Entrée invalide : attendu instanceof ${issue.expected}, reçu ${received}`;
        }
        return `Entrée invalide : attendu ${expected}, reçu ${received}`;
      }
      default:
        return `Entrée invalide`;
    }
  };
};
