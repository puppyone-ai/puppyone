// One lease per login, including signing out and back in as the same owner.
// Access-token refresh does not change the owner or interrupt an active read.
let revision = 0;
export function loginRevision() { return revision; }

let lease = new AbortController();
let owner: string | null | undefined;

export function currentLogin() {
  return lease.signal;
}

export function observeLogin(user: string | null) {
  if (owner !== undefined && owner !== user) {
    const previous = lease;
    revision++;
    lease = new AbortController();
    owner = user;
    previous.abort(new DOMException('Login changed', 'AbortError'));
  } else {
    owner = user;
  }
}

export function retireLogin() {
  const previous = lease;
  revision++;
  lease = new AbortController();
  owner = null;
  previous.abort(new DOMException('Signed out', 'AbortError'));
}

export function checkOwner(expected: string) {
  if (owner !== expected) throw new DOMException('Login changed', 'AbortError');
}
