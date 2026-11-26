defmodule ShopWeb.UserSessionControllerTest do
  test "rejects a blank password", %{conn: conn, user: user} do
    user = set_password(user)

    conn =
      conn
      |> log_in_user(user)
      |> post(~p"/users/reauthenticate", %{
        "return_to" => "/admin",
        "user" => %{"current_password" => ""}
      })

    assert redirected_to(conn) == ~p"/users/reauthenticate?return_to=#{"/admin"}"
    assert Phoenix.Flash.get(conn.assigns.flash, :error) == "Invalid password"
  end
end
