const handlers = new Map();
let renderPage = async () => {};

export function registerActions(actions) {
  Object.entries(actions).forEach(([name, handler]) => handlers.set(name, handler));
}

export function getAction(name) {
  return handlers.get(name);
}

export function setRenderer(fn) {
  renderPage = fn;
}

export async function refresh(options = {}) {
  await renderPage(options);
}
