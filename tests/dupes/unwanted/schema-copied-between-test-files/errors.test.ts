const Address = z.object({
  street: z.string(),
  unit: z.string().optional(),
  region: z.string().nullable(),
  lines: z.array(z.object({ text: z.union([z.string(), z.boolean()]) })),
});

test("reports every error", () => {
  const result = Address.safeParse({});
  expect(result.error?.issues.length).toEqual(3);
});
