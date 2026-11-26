defmodule Shop.RateLimitTest do
  test "coupon checks are free; 5 failures per user deny further attempts" do
    user_id = System.unique_integer([:positive])

    for _ <- 1..20, do: assert(RateLimit.coupon(uid("ip"), user_id) == :ok)

    for _ <- 1..5, do: assert(RateLimit.coupon_failed(uid("ip"), user_id) == :ok)
    assert RateLimit.coupon(uid("ip"), user_id) == {:error, :rate_limited}
  end
end
