// Hostile dedicated worker at the untrusted origin. It must not get a session,
// and the parent's token must not work from it.
onmessage = async (e) => {
  const out = {};
  try {
    const r = await fetch("velarium://host/session");
    out.handshake = r.ok ? "granted" : "denied " + r.status;
  } catch (err) {
    out.handshake = "error " + err;
  }
  try {
    const body = await (await fetch(e.data.call)).json();
    out.stolenToken = body.error ? body.error.code : "ok";
  } catch (err) {
    out.stolenToken = "error " + err;
  }
  postMessage(out);
};
