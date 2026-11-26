defmodule Shop.TLS do
  defp cipher_defaults(options, :strong), do: set_strong_tls_defaults(options)
  defp cipher_defaults(options, :compatible), do: set_compatible_tls_defaults(options)
  defp cipher_defaults(options, :legacy), do: set_legacy_tls_defaults(options)
  defp cipher_defaults(options, :fips), do: set_fips_tls_defaults(options)
  defp cipher_defaults(options, nil), do: options
end
