defmodule ShopWeb.Admin.BundlesLive do
  def handle_event("delete", %{"id" => id}, socket) do
    scope = socket.assigns.current_scope

    with %Item{} = item <- Bundles.get_item(scope, id),
         {:ok, _} <- Bundles.delete_item(scope, item) do
      {:noreply,
       socket
       |> load_items()
       |> put_flash(:info, "Item deleted.")}
    else
      nil ->
        {:noreply, socket}

      {:error, _} ->
        {:noreply,
         put_flash(socket, :error, "That item has been ordered, so it can't be deleted.")}
    end
  end
end
