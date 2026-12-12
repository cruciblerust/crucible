<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Closure;
use Error;

/**
 * `expect(fn () => ...)->eventually($seconds)`: the next matcher asked again, of what the
 * closure answers anew each time, until it holds or the time runs out. A wait ends when its
 * condition holds, where a fixed sleep guesses how long that takes.
 *
 * Between tries it sleeps until the next one is worth asking. With `changes: $path`, a file
 * or a folder, that is when the path changes: crucible watches it (Binary) and wakes the
 * wait, so a condition another process makes true is asked again at once and no sooner. With
 * no path, or no crucible to watch it, the wait asks on a clock of its own: 1 ms, doubling
 * up to 100 ms, so a condition that holds at once costs nothing and a slow one is not asked
 * a thousand times a second.
 *
 * Only a matcher that does not hold is asked again; anything else the closure or matcher
 * throws is the test's at once. The assertions counted are the try that held. When the time
 * runs out, the last answer fails the test, saying how long it asked.
 */
final class Eventually
{
    public function __construct(
        private readonly Closure $read,
        private readonly float $seconds,
        private readonly ?string $changes,
        private readonly string $message,
        private readonly bool $negated = false,
    ) {}

    public function __get(string $name): self
    {
        if ($name === 'not') {
            return new self($this->read, $this->seconds, $this->changes, $this->message, !$this->negated);
        }

        throw new Error("expect()->eventually() has no `{$name}` to read: it asks the next matcher until it holds");
    }

    /** @param list<mixed> $arguments */
    public function __call(string $name, array $arguments): Expectation
    {
        $deadline = hrtime(true) + (int) ($this->seconds * 1e9);
        $pause    = 1_000;
        $before   = Assertions::$count;
        // Watched before the first try, so a change made while it is asked still wakes the wait.
        $watched  = $this->changes !== null && Binary::ask('test:watch', ['path' => $this->path($this->changes)]) === 'watching';

        while (true) {
            Assertions::$count = $before;
            try {
                return (new Expectation(($this->read)(), $this->negated, $this->message))->{$name}(...$arguments);
            } catch (AssertionFailed|PhpUnit\AssertionFailedError $failed) {
                $left = ($deadline - hrtime(true)) / 1e9;
                if ($left <= 0) {
                    throw new AssertionFailed("After {$this->seconds} s of asking: " . $failed->getMessage());
                }
            }
            if ($watched) {
                // A watch that ends, or no one to answer, leaves the wait to its own clock.
                $watched = in_array(Binary::ask('test:wait', ['seconds' => $left]), ['changed', 'timeout'], true);
                if ($watched) {
                    continue;
                }
            }
            usleep($pause);
            $pause = min($pause * 2, 100_000);
        }
    }

    /** The path as crucible, working in another folder, reads it. */
    private function path(string $path): string
    {
        return str_starts_with($path, '/') ? $path : getcwd() . '/' . $path;
    }
}
