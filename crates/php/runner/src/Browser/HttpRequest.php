<?php

declare(strict_types=1);

namespace Crucible2\Runner\Browser;

/** One request a page made, as crucible read it off the wire. Header names are lowercase. */
final readonly class HttpRequest
{
    /** @param array<string, string> $headers */
    public function __construct(
        public string $method,
        public string $uri,
        public array $headers,
        public string $body = '',
    ) {}

    public function path(): string
    {
        $path = parse_url($this->uri, PHP_URL_PATH);

        return is_string($path) ? $path : '/';
    }

    /** @return array<string, mixed> */
    public function query(): array
    {
        $query = parse_url($this->uri, PHP_URL_QUERY);
        if (!is_string($query)) {
            return [];
        }
        parse_str($query, $parameters);

        return array_combine(array_map('strval', array_keys($parameters)), $parameters);
    }

    public function header(string $name): ?string
    {
        return $this->headers[strtolower($name)] ?? null;
    }
}
