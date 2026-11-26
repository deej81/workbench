export class UndefinedField extends Field<undefined, UndefinedFieldDef, undefined> {
  _parse(input: ParseInput): ParseReturnType<this["_output"]> {
    const parsedType = this._getType(input);
    if (parsedType !== ParsedType.undefined) {
      const ctx = this._getOrReturnCtx(input);
      addIssueToContext(ctx, {
        code: IssueCode.invalid_type,
        expected: ParsedType.undefined,
        received: ctx.parsedType,
      });
      return INVALID;
    }
    return OK(input.data);
  }

  static create = (params?: RawCreateParams): UndefinedField => {
    return new UndefinedField({
      typeName: FieldKind.UndefinedField,
      ...processCreateParams(params),
    });
  };
}
