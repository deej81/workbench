# Each exception is a message and a status. Exceptions are declared this way,
# so the modules share only the form.

defmodule Shop.BadRequestError do
  @moduledoc """
  The request will not be processed due to a client error.
  """

  defexception message: "could not process the request due to client error", plug_status: 400
end
