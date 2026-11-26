// The same schema defined in two test files rather than shared.

const Address = z.object({
  street: z.string(),
  unit: z.string().optional(),
  region: z.string().nullable(),
  lines: z.array(z.object({ text: z.union([z.string(), z.boolean()]) })),
});

test("unit is optional", () => {
  expect(Address.safeParse({ street: "High St", region: null, lines: [] }).success).toEqual(true);
});
