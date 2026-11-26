// Field classes that differ only in the type they accept, so one generic
// class could serve both.

export class NullField extends Field<null, NullFieldDef, null> {
  _parse(input: ParseInput): ParseReturnType<this["_output"]> {
    const parsedType = this._getType(input);
    if (parsedType !== ParsedType.null) {
      const ctx = this._getOrReturnCtx(input);
      addIssueToContext(ctx, {
        code: IssueCode.invalid_type,
        expected: ParsedType.null,
        received: ctx.parsedType,
      });
      return INVALID;
    }
    return OK(input.data);
  }

  static create = (params?: RawCreateParams): NullField => {
    return new NullField({
      typeName: FieldKind.NullField,
      ...processCreateParams(params),
    });
  };
}
