import { isWalletCallback } from "../features/identity/walletProtocol";

export function redirectSystemPath({ path, initial }: { path: string; initial: boolean }) {
  if (!isWalletCallback(path)) return path;
  // A live callback goes to the existing Settings screen through Linking.
  // A cold start has no active attempt and must never forward its query to the router.
  return initial ? "/settings" : null;
}
