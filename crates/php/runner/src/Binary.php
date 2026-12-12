<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Crucible2\Runner\Browser\Browsing;
use Crucible2\Runner\Browser\ProtocolError;
use Throwable;

/**
 * The runner's one channel back from crucible: it writes an event and reads crucible's
 * answer, one line on STDIN. A STDIN that ends is a run with no crucible to answer, the
 * runner started by hand or by a test, and the caller goes on without it.
 *
 * Asked: `suite:alone`, answered `go` once no other file runs; `test:watch`, answered
 * `watching` once crucible watches the path, or why it cannot; `test:wait`, answered
 * `changed` or `timeout`; `browser:ask`, answered `{"ok": ...}` or `{"error": "..."}`
 * (`browser()`).
 *
 * While the runner waits, a page crucible drives may ask for an address: such a line is
 * `{"request": ...}`, served by the declared handler and answered with `browser:response`
 * (Browsing::serve), and the wait goes on. So the application the test booted answers the
 * page, in this process, whatever the test faked.
 */
final class Binary
{
    public static ?Events $events = null;

    /** What the handler threw while a browser call waited: the test's error once the call returns. */
    private static ?Throwable $thrown = null;

    /**
     * @param array<string, mixed> $payload
     *
     * @return ?string the answer, or null when no crucible answers
     */
    public static function ask(string $event, array $payload): ?string
    {
        if (self::$events === null) {
            return null;
        }
        self::$events->emit($event, $payload);

        return self::answer();
    }

    /**
     * One browser call: what crucible answered, or the error it named.
     *
     * @param array<string, mixed> $payload
     *
     * @return array<string, mixed>
     */
    public static function browser(string $op, array $payload): array
    {
        $line = self::ask('browser:ask', ['op' => $op, ...$payload]);
        if ($line === null) {
            throw new ProtocolError("the browser needs crucible to drive it, and none answers (browser:ask {$op})");
        }
        if (self::$thrown !== null) {
            [$thrown, self::$thrown] = [self::$thrown, null];
            throw $thrown;
        }
        $answer = json_decode($line, true);
        if (!is_array($answer)) {
            throw new ProtocolError("crucible answered browser:ask {$op} with no JSON: {$line}");
        }
        if (is_string($answer['error'] ?? null)) {
            throw new ProtocolError($answer['error']);
        }

        return is_array($answer['ok'] ?? null) ? $answer['ok'] : [];
    }

    /** The next line that is no page's request, each request served on the way. */
    private static function answer(): ?string
    {
        while (true) {
            $line = fgets(STDIN);
            if ($line === false) {
                return null;
            }
            if (!str_starts_with($line, '{"request":')) {
                return trim($line);
            }
            $request = json_decode($line, true)['request'] ?? null;
            if (!is_array($request) || self::$events === null) {
                continue;
            }
            try {
                $response = Browsing::serve($request);
            } catch (Throwable $e) {
                self::$thrown ??= $e;
                $response = Browsing::failed($request, $e);
            }
            self::$events->emit('browser:response', $response);
        }
    }
}
