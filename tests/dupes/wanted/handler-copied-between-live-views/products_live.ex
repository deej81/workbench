# Each admin page copies the same delete handler, changing only the context and
# the names that follow it.

defmodule ShopWeb.Admin.ProductsLive do
  def handle_event("delete", %{"id" => id}, socket) do
    scope = socket.assigns.current_scope

    with %Product{} = product <- Products.get_product(scope, id),
         {:ok, _} <- Products.delete_product(scope, product) do
      {:noreply,
       socket
       |> load_products()
       |> put_flash(:info, "Product deleted.")}
    else
      nil ->
        {:noreply, socket}

      {:error, _} ->
        {:noreply,
         put_flash(socket, :error, "That product has been ordered, so it can't be deleted.")}
    end
  end
end
