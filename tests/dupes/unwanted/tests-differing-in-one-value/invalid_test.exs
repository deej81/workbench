# Tests that differ in one value. Test code is skipped, because
# tests are often written out in full on purpose.

defmodule ShopWeb.UserSessionControllerTest do
  test "rejects an invalid password", %{conn: conn, user: user} do
    user = set_password(user)

    conn =
      conn
      |> log_in_user(user)
      |> post(~p"/users/reauthenticate", %{
        "return_to" => "/admin",
        "user" => %{"current_password" => "wrong"}
      })

    assert redirected_to(conn) == ~p"/users/reauthenticate?return_to=#{"/admin"}"
    assert Phoenix.Flash.get(conn.assigns.flash, :error) == "Invalid password"
  end
end
