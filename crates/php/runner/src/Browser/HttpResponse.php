<?php

declare(strict_types=1);

namespace Crucible2\Runner\Browser;

/** What a handler answers a page's request with. crucible writes it to the page. */
final readonly class HttpResponse
{
    /** @param array<string, string> $headers beside the content type, which crucible writes */
    public function __construct(
        public string $body = '',
        public int $status = 200,
        public string $contentType = 'text/html; charset=utf-8',
        public array $headers = [],
    ) {}

    public static function html(string $body): self
    {
        return new self($body);
    }

    public static function notFound(): self
    {
        return new self('Not Found', 404, 'text/plain; charset=utf-8');
    }
}
