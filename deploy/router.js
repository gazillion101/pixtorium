// pixtorium.com viewer-request function (docs/requirements/site.md, W-7):
// www goes to the bare domain, /app gets its slash, directory URLs serve
// their index.html.
function handler(event) {
    var request = event.request;
    var host = request.headers.host ? request.headers.host.value : "";
    if (host === "www.pixtorium.com") {
        var qs = Object.keys(request.querystring).length
            ? "?" + Object.keys(request.querystring).map(function (k) {
                  return k + "=" + request.querystring[k].value;
              }).join("&")
            : "";
        return {
            statusCode: 301,
            statusDescription: "Moved Permanently",
            headers: { location: { value: "https://pixtorium.com" + request.uri + qs } },
        };
    }
    var uri = request.uri;
    if (uri.match(/\.[a-zA-Z0-9]+$/)) {
        return request;
    }
    if (!uri.endsWith("/")) {
        return {
            statusCode: 301,
            statusDescription: "Moved Permanently",
            headers: { location: { value: uri + "/" } },
        };
    }
    request.uri = uri + "index.html";
    return request;
}
