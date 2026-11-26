import { bench } from "vitest";
import { z } from "zod";

const schema = z.object({
  id: z.number(),
  name: z.string(),
  email: z.string().email(),
  tags: z.array(z.string()),
  address: z.object({ street: z.string(), city: z.string() }),
});
const order = { id: 1, name: "Ada", email: "ada@example.com", tags: [], address: { street: "1 Main St", city: "Leeds" } };

bench("safeParse", () => {
  schema.safeParse(order);
});
