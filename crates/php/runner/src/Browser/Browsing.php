<?php

declare(strict_types=1);

namespace Crucible2\Runner\Browser;

use Crucible2\Runner\Binary;
use Error;
use Throwable;

/**
 * `visit()`, as Crucible's browser tier gives it: a page in a context of its own, which
 * crucible closes when the test ends (Runner). crucible drives the browser and owns the
 * address the page loads from; each request the page makes comes back here to be served by
 * the declared handler, in the test's process (Binary).
 */
final class Browsing
{
    /** The declared request handler's class; null when the run declares no browser. */
    public static ?string $handler = null;

    private static ?RequestHandler $serving = null;

    /** The running test's last page, so its end has contexts to close and a page to show. */
    private static ?Page $last = null;

    /** @param string|list<string> $url an address, or a path the declared handler serves */
    public static function visit(array|string $url, mixed $options = null): Page
    {
        if (self::$handler === null) {
            throw new ProtocolError('visit(): the run declares no browser; the root crucible.toml declares one with [php.browser] requestHandler = ...');
        }
        if (!is_string($url) || $options !== null) {
            throw new Error('visit() in crucible takes one address and no context options');
        }
        $page       = Binary::browser('visit', ['url' => $url]);
        self::$last = new Page((string) ($page['page'] ?? ''));

        return self::$last;
    }

    /**
     * Closes the contexts the test's pages opened. A test that did not pass leaves its last
     * page as tests/Browser/Screenshots/<its name>.png first; a page too far gone to paint
     * adds why to the message, never in place of it.
     *
     * @return ?string why the screenshot was not taken, or null
     */
    public static function end(string $name, bool $passed): ?string
    {
        $page = self::$last;
        if ($page === null) {
            return null;
        }
        self::$last = null;
        $why = null;
        if (!$passed) {
            try {
                $folder = getcwd() . '/tests/Browser/Screenshots';
                if (!is_dir($folder) && !mkdir($folder, 0o755, true)) {
                    throw new ProtocolError("could not create {$folder}");
                }
                $slug = trim((string) preg_replace('/[^\w-]+/', '_', $name), '_');
                $page->screenshotTo($folder . '/' . ($slug === '' ? 'test' : $slug) . '.png');
            } catch (Throwable $e) {
                $why = 'no screenshot: ' . $e->getMessage();
            }
        }
        Binary::browser('end', []);

        return $why;
    }

    /**
     * A page's request, served by the declared handler.
     *
     * @param array<string, mixed> $request id, method, uri, headers, body (base64)
     *
     * @return array<string, mixed> the `browser:response` payload
     */
    public static function serve(array $request): array
    {
        self::$serving ??= self::handler();
        $headers = array_change_key_case(array_map('strval', (array) ($request['headers'] ?? [])));
        $response = self::$serving->handle(new HttpRequest(
            (string) ($request['method'] ?? 'GET'),
            (string) ($request['uri'] ?? '/'),
            $headers,
            (string) base64_decode((string) ($request['body'] ?? ''), true),
        ));

        return [
            'id'          => $request['id'] ?? 0,
            'status'      => $response->status,
            'contentType' => $response->contentType,
            'headers'     => $response->headers === [] ? (object) [] : $response->headers,
            'body'        => base64_encode($response->body),
        ];
    }

    /**
     * What the page is answered when the handler threw: a 500 with the error. The test errors
     * with it once the call it waits on returns (Binary).
     *
     * @param array<string, mixed> $request
     *
     * @return array<string, mixed>
     */
    public static function failed(array $request, Throwable $e): array
    {
        return [
            'id'          => $request['id'] ?? 0,
            'status'      => 500,
            'contentType' => 'text/plain; charset=utf-8',
            'headers'     => (object) [],
            'body'        => base64_encode($e::class . ': ' . $e->getMessage()),
        ];
    }

    private static function handler(): RequestHandler
    {
        $class = (string) self::$handler;
        if (!class_exists($class)) {
            throw new ProtocolError("the declared request handler {$class} is no class");
        }
        $handler = new $class();
        if (!$handler instanceof RequestHandler) {
            throw new ProtocolError("the declared request handler {$class} does not implement RequestHandler");
        }

        return $handler;
    }
}
