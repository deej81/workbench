defmodule ShopWeb.Admin.BundlesLive do
  def handle_event("delete", %{"id" => id}, socket) do
    scope = socket.assigns.current_scope

    with %Bundle{} = bundle <- Bundles.get_bundle(scope, id),
         {:ok, _} <- Bundles.delete_bundle(scope, bundle) do
      {:noreply,
       socket
       |> load_bundles()
       |> put_flash(:info, "Bundle deleted.")}
    else
      nil ->
        {:noreply, socket}

      {:error, _} ->
        {:noreply,
         put_flash(socket, :error, "That bundle has been ordered, so it can't be deleted.")}
    end
  end
end
