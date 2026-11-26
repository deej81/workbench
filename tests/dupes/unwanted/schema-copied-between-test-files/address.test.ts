// The same schema defined in two test files. Test code is skipped, because
// tests are often written out in full on purpose.

const Address = z.object({
  street: z.string(),
  unit: z.string().optional(),
  region: z.string().nullable(),
  lines: z.array(z.object({ text: z.union([z.string(), z.boolean()]) })),
});

test("unit is optional", () => {
  expect(Address.safeParse({ street: "High St", region: null, lines: [] }).success).toEqual(true);
});
