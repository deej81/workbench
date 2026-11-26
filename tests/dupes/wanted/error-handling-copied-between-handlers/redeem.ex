# Every handler that checks a code repeats the same error handling.

defmodule ShopWeb.GiftCards do
  def handle_event("redeem", %{"card" => %{"code" => code}}, socket) do
    user = socket.assigns.current_scope.user

    with :ok <- RateLimit.code(socket.assigns.client_ip, user.id),
         true <- GiftCards.valid_code?(user, code) do
      {:noreply, put_flash(socket, :info, "Gift card redeemed.")}
    else
      {:error, :rate_limited} ->
        {:noreply,
         put_flash(socket, :error, "Too many attempts. Please wait a moment and try again.")}

      false ->
        RateLimit.code_failed(socket.assigns.client_ip, user.id)
        {:noreply, put_flash(socket, :error, "Invalid code.")}

      _ ->
        {:noreply, put_flash(socket, :error, "Invalid code.")}
    end
  end
end
