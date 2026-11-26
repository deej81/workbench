// Each branch repeats the same block for another pattern, so a table of
// patterns and one block would do.

export function checkContact(input: ParseInput, checks: Check[], status: Status) {
  let ctx: undefined | ParseContext = undefined;
  for (const check of checks) {
    if (check.kind === "min") {
      status.dirty();
    } else if (check.kind === "email") {
      if (!emailRegex.test(input.data)) {
        ctx = this._getOrReturnCtx(input, ctx);
        addIssueToContext(ctx, {
          validation: "email",
          code: IssueCode.invalid_string,
          message: check.message,
        });
        status.dirty();
      }
    } else if (check.kind === "phone") {
      if (!phoneRegex.test(input.data)) {
        ctx = this._getOrReturnCtx(input, ctx);
        addIssueToContext(ctx, {
          validation: "phone",
          code: IssueCode.invalid_string,
          message: check.message,
        });
        status.dirty();
      }
    }
  }
  return ctx;
}
