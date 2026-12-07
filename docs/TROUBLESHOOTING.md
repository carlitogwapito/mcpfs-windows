# Troubleshooting

| Symptom | What to check |
| --- | --- |
| Windows cannot run the executable | The archive targets Windows x64, not ARM64 or x86. If Windows or your organization blocks an unsigned binary, follow its policy or build the reviewed source. Do not override the warning. |
| Output folder already exists | Choose a new output folder. The tool never overwrites a previous view to refresh it. |
| Index or member checksum mismatch | Do not serve the view or replace its expected pin. Check that you are using the approved generation and that the files stayed together. Rebuild from the approved inputs if needed. |
| Public capture fails or times out | Try the offline demo while checking public endpoint reachability. The live adapter supports OpenAI Docs only and does not follow redirects. |
| The MCP client does not show resources | Confirm the client supports MCP resources over stdio and that the absolute executable path, view path, and expected index hash are correct. Otherwise, read the view files directly. |

When opening an issue, include the version, Windows architecture, command,
and a sanitized error message. Use the offline demo or a synthetic fixture
to reproduce the problem. Do not attach a private catalog, credentials,
machine-specific paths, or an IDE profile.
