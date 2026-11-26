# Two form handlers share a pipeline, but each one's substance is the changeset
# function and its options. The shared tail is framework boilerplate, and a
# merged helper would have to take both as arguments, hiding them from the
# handler.

defmodule ShopWeb.Settings do
  def handle_event("validate_email", params, socket) do
    %{"user" => user_params} = params

    email_form =
      socket.assigns.current_scope.user
      |> Accounts.change_user_email(user_params, validate_unique: false)
      |> Map.put(:action, :validate)
      |> to_form()

    {:noreply, assign(socket, email_form: email_form)}
  end
end
