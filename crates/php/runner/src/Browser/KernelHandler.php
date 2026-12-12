<?php

declare(strict_types=1);

namespace Crucible2\Runner\Browser;

use Illuminate\Container\Container;
use Illuminate\Contracts\Http\Kernel;
use Illuminate\Http\Request;

/**
 * A page's request through the Laravel application the test booted: its HTTP kernel, from
 * the container, handles and terminates it, as a server would. Crucible's Laravel bridge
 * names it `BrowserKernelHandler`.
 */
final readonly class KernelHandler implements RequestHandler
{
    public function handle(HttpRequest $request): HttpResponse
    {
        if (!class_exists(Container::class) || !Container::getInstance()->bound(Kernel::class)) {
            throw new ProtocolError('no Laravel application is booted in this test to answer the page: the test boots it before it visits');
        }
        $kernel = Container::getInstance()->make(Kernel::class);

        $server = [
            'REQUEST_METHOD' => strtoupper($request->method),
            'REQUEST_URI'    => $request->uri,
            'SERVER_NAME'    => '127.0.0.1',
            'HTTP_HOST'      => $request->headers['host'] ?? '127.0.0.1',
        ];
        foreach ($request->headers as $name => $value) {
            $server['HTTP_' . strtoupper(str_replace('-', '_', $name))] = $value;
        }
        // CGI names the body's headers without the prefix.
        foreach (['content-type' => 'CONTENT_TYPE', 'content-length' => 'CONTENT_LENGTH'] as $header => $variable) {
            if (isset($request->headers[$header])) {
                $server[$variable] = $request->headers[$header];
            }
        }

        $laravel  = Request::create($request->uri, strtoupper($request->method), [], [], [], $server, $request->body);
        $response = $kernel->handle($laravel);
        $kernel->terminate($laravel, $response);

        $headers = [];
        foreach ($response->headers->allPreserveCase() as $name => $values) {
            if (in_array(strtolower((string) $name), ['content-type', 'content-length'], true)) {
                continue;
            }
            foreach ((array) $values as $value) {
                if (is_string($value)) {
                    $headers[ucwords((string) $name, '-')] = $value;
                }
            }
        }
        $type = $response->headers->get('Content-Type');

        return new HttpResponse((string) $response->getContent(), $response->getStatusCode(), is_string($type) && $type !== '' ? $type : 'text/html; charset=utf-8', $headers);
    }
}
