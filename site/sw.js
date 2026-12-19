// Retire the previous PWA without touching projects stored in IndexedDB.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", event => {
  event.waitUntil(self.registration.unregister());
});
