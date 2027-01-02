# Sign-in

People log in with GitHub or with an OpenID Connect provider. An installation has one of the two. In both, replace `https://polder.acme.example` with the address of your installation, which is also `PUBLIC_URL`.

Logging in at the provider is not enough to get in: people need an invitation, unless `OPEN_SIGN_UP` is on.

## GitHub

Make an OAuth app at GitHub under [Settings, Developer settings, OAuth Apps](https://github.com/settings/developers):

| Field | Value |
| --- | --- |
| Homepage URL | `https://polder.acme.example` |
| Authorization callback URL | `https://polder.acme.example/github` |

Set `GITHUB_CLIENT_ID` to the client ID and `GITHUB_CLIENT_SECRET` to a client secret of that app.

## OpenID Connect

Any provider with OpenID Connect discovery works, such as Keycloak, Authentik, Google, GitLab or Microsoft Entra ID. Make a client (also called an application) there:

| Field | Value |
| --- | --- |
| Type | Web application with a client secret, using the authorization code flow |
| Redirect URL | `https://polder.acme.example/oidc` |
| Scopes | `openid` and `profile` |

| Setting | Value |
| --- | --- |
| `OIDC_ISSUER` | The issuer, written exactly as the provider writes it. It must be an https address, or on the same computer. |
| `OIDC_CLIENT_ID` | The client ID |
| `OIDC_CLIENT_SECRET` | The client secret |
| `OIDC_NAME` | Optional. What the button calls the provider, such as `Acme login`. |

With a provider that anybody can make an account at, such as Google or GitHub, keep `OPEN_SIGN_UP` off.

## Change the provider

After a change of provider, accounts stay but people cannot log in until they accept a new invitation, which links their account at the new provider. An admin who is still logged in makes those from the People page. For the first one, see [Nobody can log in](operations.md#nobody-can-log-in).
