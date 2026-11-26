// Tests that differ only in which global they remove could be one test over a
// list of globals.

test("parses when Date is undefined", () => {
  delete (globalThis as any).Date;
  const result = z.object({}).safeParse({});
  expect(result.success).toEqual(true);
  globalThis.Date = RealDate;
});
