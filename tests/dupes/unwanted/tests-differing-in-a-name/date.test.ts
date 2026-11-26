// Tests that differ in which global they remove. Test code is skipped,
// because tests are often written out in full on purpose.

test("parses when Date is undefined", () => {
  delete (globalThis as any).Date;
  const result = z.object({}).safeParse({});
  expect(result.success).toEqual(true);
  globalThis.Date = RealDate;
});
