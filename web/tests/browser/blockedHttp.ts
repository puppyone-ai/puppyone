// Browser fixtures replace only the final network adapter. Keep real
// Application operations and WASM admission, and fail on unexpected calls.
export function blocked() {
  throw new Error('Unexpected HTTP request in browser fixture');
}

export const apiBlob = blocked;
export const loginResponse = blocked;
export const publicJson = blocked;
export const signedApiResource = blocked;
export const submitDeviceProof = blocked;
