test("parses a set", () => {
  const result = tags.safeParse(new Set(["first", "second"]));
  if (result.success) {
    expect(result.data.has("first")).toEqual(true);
    expect(result.data.has("second")).toEqual(true);
    expect(result.data.has("third")).toEqual(false);
  }
});
