# Tests that differ in the limit they exercise. Test code is skipped,
# because tests are often written out in full on purpose.

defmodule Shop.RateLimitTest do
  test "login checks are free; 5 failures per user deny further attempts" do
    user_id = System.unique_integer([:positive])

    for _ <- 1..20, do: assert(RateLimit.login(uid("ip"), user_id) == :ok)

    for _ <- 1..5, do: assert(RateLimit.login_failed(uid("ip"), user_id) == :ok)
    assert RateLimit.login(uid("ip"), user_id) == {:error, :rate_limited}
  end
end
