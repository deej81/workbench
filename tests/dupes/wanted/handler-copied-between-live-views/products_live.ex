# Each admin page copies the same delete handler, changing only the context.

defmodule ShopWeb.Admin.ProductsLive do
  def handle_event("delete", %{"id" => id}, socket) do
    scope = socket.assigns.current_scope

    with %Item{} = item <- Products.get_item(scope, id),
         {:ok, _} <- Products.delete_item(scope, item) do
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
