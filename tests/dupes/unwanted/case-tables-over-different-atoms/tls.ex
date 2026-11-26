# Two option tables share a shape because atom dispatch looks alike, but they
# configure different things and change independently. Elixir's patterns are
# atoms, so this is the Elixir form of matches-mapping-different-enums.

defmodule Shop.TLS do
  defp cipher_defaults(options, cipher_suite) do
    case cipher_suite do
      :strong -> set_strong_tls_defaults(options)
      :compatible -> set_compatible_tls_defaults(options)
      :legacy -> set_legacy_tls_defaults(options)
      :modern -> set_modern_tls_defaults(options)
      nil -> options
      _ -> fail("unknown :cipher_suite named #{inspect(cipher_suite)}")
    end
  end
end
