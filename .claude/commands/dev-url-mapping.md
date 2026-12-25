---
description: Route a production domain to a local dev server through Cheolsu Proxy, including HTTPS and HMR. Use when the user wants to test local changes on a real domain in a browser or app WebView.
---

# Local Development URL Mapping with Cheolsu Proxy

Redirect production domain traffic to a local dev server so you can test changes in browsers and app WebViews without deploying.

## Usage

`/dev-url-mapping <production-domain> <local-server-address>`

Example: `/dev-url-mapping app.example.com localhost:3000`

## What This Does

Sets up:

1. **MapRemote** — Redirects `https://app.example.com/*` → `http://localhost:3000/*`
2. **SSL Proxying** — Checks that HTTPS interception covers the domain, and enables it if not
3. **Header Rewrite** — Rewrites Origin/Host headers so HMR works without dev server config changes

## Execution Steps

### Step 1: Add MapRemote Rule

Redirect production domain requests to the local dev server.

```bash
cheolsu rule add \
  --name "<domain> to localhost" \
  --pattern "*<domain>*" \
  --action-type map_remote \
  --target-url "http://<local-address>" \
  --preserve-path true
```

### Step 2: Check HTTPS Interception

MapRemote needs HTTPS interception for the domain. The default mode (blacklist) already intercepts every domain that is not excluded, so check the certificate issuer first:

```bash
curl -x http://127.0.0.1:8100 https://<domain>/ -k -v -s -o /dev/null 2>&1 | grep issuer
```

If the issuer is "Cheolsu Proxy Root CA", go to Step 3. Otherwise the domain was bypassed after a TLS failure (see Troubleshooting) or is excluded by the SSL Proxying list.

The command below replaces the whole list and switches to whitelist mode, so every domain that is not listed stops being decrypted. Before running it, confirm with the user and add the entries they already have (desktop app: Settings → SSL Proxying). An entry without a port matches every port, including the HMR WebSocket.

```bash
cheolsu settings ssl-proxying-list \
  --mode whitelist \
  --entry "<domain>=true"
```

### Step 3: Rewrite Origin/Host Headers (for HMR)

Prevents dev server from rejecting proxied requests due to mismatched Host header.
Works with all bundlers (webpack, rspack, Vite, Next.js) without any dev server config changes.

```bash
cheolsu rule add \
  --name "rewrite origin for HMR" \
  --pattern "*<domain>*" \
  --action-type modify_request \
  --add-header "Origin=http://<local-address>" \
  --add-header "Host=<local-address>"
```

### Step 4: Verify Setup

```bash
cheolsu rule list
cheolsu status
```

## Verification

```bash
# Verify via curl (should return local dev server content)
curl -x http://127.0.0.1:8100 https://<domain>/ -k -s | head -5

# Check certificate issuer (should be "Cheolsu Proxy Root CA")
curl -x http://127.0.0.1:8100 https://<domain>/ -v -s -o /dev/null 2>&1 | grep issuer
```

## Troubleshooting

### SSL interception not working (original certificate returned)

**Cause**: Domain is recorded in `tls_passthrough.json` as a failed TLS handshake and auto-bypassed.

```bash
# Check (macOS)
grep "<domain>" "$HOME/Library/Application Support/com.cheolsu-proxy/tls_passthrough.json"

# Fix: Remove the entry and restart Cheolsu Proxy
```

### HMR (Hot Module Replacement) not working

1. Verify Step 3 (Origin/Host header rewrite) is configured
2. Verify HTTPS interception covers the domain (Step 2)

**Alternative: Configure dev server directly**

Instead of proxy header rewrite, you can allow the host in dev server config:

```js
// rspack / webpack
devServer: { allowedHosts: 'all' }

// Vite 6+
server: { allowedHosts: true }

// Next.js 15.2.3+
module.exports: { allowedDevOrigins: ['<domain>'] }
```

### iOS Simulator SSL error (-1200)

Install CA certificate:

```bash
xcrun simctl keychain booted add-root-cert \
  "$HOME/Library/Application Support/com.cheolsu-proxy/cheolsu-proxy.cer"
```

## Cleanup (after development)

```bash
cheolsu rule list          # Check rule IDs
cheolsu rule remove <id>   # Remove MapRemote rule
cheolsu rule remove <id>   # Remove HMR header rule
```

If Step 2 changed the SSL Proxying list, restore its previous mode and entries too.
