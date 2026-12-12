<?php

declare(strict_types=1);

namespace Crucible2\Runner\Browser;

/**
 * What answers a page's requests, in the test's own process: whatever the test faked, the
 * page sees. The run declares the class (`"browser": {"requestHandler": ...}`).
 */
interface RequestHandler
{
    public function handle(HttpRequest $request): HttpResponse;
}
