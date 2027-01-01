/** HIC challenge signing bridge: Tauri Keychain/Touch ID on desktop,
 *  WebAuthn UV in web mode, WebCrypto Ed25519 (IndexedDB) fallback.
 *  Never exposes or transmits raw private keys. */

export interface OperatorKeyInfo {
  operator_id: string;
  key_fingerprint: string;
  public_key_b64: string;
  auth_assurance: string;
  hardware_backed: boolean;
}

export interface HicAttestation {
  attestation_id: string;
  operator_id: string;
  key_fingerprint: string;
  auth_assurance: string;
  decision: string;
  target_action_hash: string;
  run_id: string;
  timestamp_utc: string;
  signature_b64: string;
  webauthn_client_data_b64?: string | null;
  webauthn_authenticator_data_b64?: string | null;
}

const b64urlDecode = (s: string) => {
  const pad = s.length % 4 ? "=".repeat(4 - (s.length % 4)) : "";
  const bin = atob(s.replace(/-/g, "+").replace(/_/g, "/") + pad);
  return Uint8Array.from(bin, (c) => c.charCodeAt(0));
};
const bytesToB64 = (b: Uint8Array) => btoa(String.fromCharCode(...b));
const hex = (b: Uint8Array) => Array.from(b).map((x) => x.toString(16).padStart(2, "0")).join("");

export const isTauri = () =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function webCryptoKey(): Promise<{ key: CryptoKey; fingerprint: string; publicKeyB64: string }> {
  const store = "fox-hic";
  const db = await new Promise<IDBDatabase>((resolve, reject) => {
    const req = indexedDB.open(store, 1);
    req.onupgradeneeded = () => req.result.createObjectStore("keys");
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
  const read = () => new Promise<CryptoKeyPair | undefined>((resolve, reject) => {
    const tx = db.transaction("keys", "readonly");
    const req = tx.objectStore("keys").get("operator");
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
  const write = (pair: CryptoKeyPair) => new Promise<void>((resolve, reject) => {
    const tx = db.transaction("keys", "readwrite");
    tx.objectStore("keys").put(pair, "operator");
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
  });
  let pair = await read();
  if (!pair) {
    pair = await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"]);
    await write(pair);
  }
  const raw = new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey));
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", raw));
  return { key: pair.privateKey, fingerprint: hex(digest.slice(0, 32)), publicKeyB64: bytesToB64(raw) };
}

export async function getOrCreateOperatorKey(): Promise<OperatorKeyInfo> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<OperatorKeyInfo>("hic_get_or_create_operator_key");
  }
  if (typeof PublicKeyCredential !== "undefined" && window.isSecureContext) {
    // Passkey presence check (resident credential discovery); if none,
    // fall through to WebCrypto software fallback.
    try {
      const cred = await navigator.credentials.get({
        publicKey: {
          challenge: new Uint8Array(32),
          userVerification: "required",
          allowCredentials: [],
        },
      });
      if (cred) {
        return {
          operator_id: "spiffe://fox-os.local/operator/web-passkey",
          key_fingerprint: hex(new Uint8Array((cred as PublicKeyCredential).rawId).slice(0, 32)),
          public_key_b64: "",
          auth_assurance: "webauthn_uv",
          hardware_backed: true,
        };
      }
    } catch { /* no passkey enrolled */ }
  }
  const k = await webCryptoKey();
  return {
    operator_id: "spiffe://fox-os.local/operator/web",
    key_fingerprint: k.fingerprint,
    public_key_b64: k.publicKeyB64,
    auth_assurance: "software_ed25519",
    hardware_backed: false,
  };
}

export async function signHicChallenge(
  runId: string,
  targetActionHash: string,
  decision: string,
): Promise<HicAttestation> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<HicAttestation>("hic_sign_challenge", {
      runId,
      targetActionHash,
      decision,
    });
  }
  const keyInfo = await getOrCreateOperatorKey();
  const timestamp_utc = new Date().toISOString();
  const attestation_id = crypto.randomUUID();

  if (keyInfo.auth_assurance === "webauthn_uv") {
    const challenge = b64urlDecode(targetActionHash);
    const cred = (await navigator.credentials.get({
      publicKey: { challenge, userVerification: "required", timeout: 60000 },
    })) as PublicKeyCredential | null;
    if (!cred) throw new Error("WebAuthn user verification cancelled");
    const resp = cred.response as AuthenticatorAssertionResponse;
    return {
      attestation_id,
      operator_id: keyInfo.operator_id,
      key_fingerprint: keyInfo.key_fingerprint,
      auth_assurance: "webauthn_uv",
      decision,
      target_action_hash: targetActionHash,
      run_id: runId,
      timestamp_utc,
      signature_b64: bytesToB64(new Uint8Array(resp.signature)),
      webauthn_client_data_b64: bytesToB64(new Uint8Array(resp.clientDataJSON)),
      webauthn_authenticator_data_b64: bytesToB64(new Uint8Array(resp.authenticatorData)),
    };
  }

  // WebCrypto software Ed25519 fallback (badged as software_ed25519)
  const k = await webCryptoKey();
  const payload = `fox.os/hic/v1|${attestation_id}|${keyInfo.operator_id}|${decision}|${runId}|${targetActionHash}|${timestamp_utc}`;
  const sig = await crypto.subtle.sign("Ed25519", k.key, new TextEncoder().encode(payload));
  return {
    attestation_id,
    operator_id: keyInfo.operator_id,
    key_fingerprint: k.fingerprint,
    auth_assurance: "software_ed25519",
    decision,
    target_action_hash: targetActionHash,
    run_id: runId,
    timestamp_utc,
    signature_b64: bytesToB64(new Uint8Array(sig)),
  };
}
