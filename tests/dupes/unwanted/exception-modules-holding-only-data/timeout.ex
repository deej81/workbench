defmodule Shop.TimeoutError do
  @moduledoc """
  Timeout while waiting for the request.
  """

  defexception message: "timeout while waiting for request data", plug_status: 408
end
