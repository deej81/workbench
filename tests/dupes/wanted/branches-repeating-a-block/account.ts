export function checkAccount(input: ParseInput, checks: Check[], status: Status) {
  let ctx: undefined | ParseContext = undefined;
  for (const check of checks) {
    if (check.kind === "min") {
      status.dirty();
    } else if (check.kind === "username") {
      if (!usernameRegex.test(input.data)) {
        ctx = this._getOrReturnCtx(input, ctx);
        addIssueToContext(ctx, {
          validation: "username",
          code: IssueCode.invalid_string,
          message: check.message,
        });
        status.dirty();
      }
    } else if (check.kind === "handle") {
      if (!handleRegex.test(input.data)) {
        ctx = this._getOrReturnCtx(input, ctx);
        addIssueToContext(ctx, {
          validation: "handle",
          code: IssueCode.invalid_string,
          message: check.message,
        });
        status.dirty();
      }
    }
  }
  return ctx;
}
