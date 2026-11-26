// The same block of assertions pasted into each test.

test("parses an array into a set", () => {
  const result = tags.safeParse(["first", "second"]);
  expect(result.success).toEqual(true);
  if (result.success) {
    expect(result.data.has("first")).toEqual(true);
    expect(result.data.has("second")).toEqual(true);
    expect(result.data.has("third")).toEqual(false);
  }
});
