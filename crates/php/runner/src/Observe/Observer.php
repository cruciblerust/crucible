<?php

declare(strict_types=1);

namespace Crucible2\Runner\Observe;

use Closure;
use ReflectionFunction;
use ReflectionMethod;
use RuntimeException;
use Throwable;
use Traversable;

/**
 * What the probes saw: for each function the tests called, the types its
 * parameters received and it returned, and the first value a phpdoc did not
 * admit. Only a call that returned counts: one that threw is a test probing
 * the edge of the contract, not the contract.
 *
 * Never the reason code under test fails: anything going wrong in here is
 * swallowed, and the call goes on as if it had not been watched.
 *
 * Driven by the probes Probes writes.
 */
final class Observer
{
    /** Distinct types kept per slot: past it a slot counts only the ones it has. */
    private const int TYPES = 24;

    /** Values kept per slot to check once the tests are over, when checking them needed a class not loaded yet. */
    private const int DEFERRED = 8;

    /**
     * Values checked per slot and type seen. A check walks the whole value, so
     * checking every call is quadratic in a loop over large arrays; a 17th
     * value of one seen type rarely refutes what 16 did not.
     */
    private const int CHECKS = 16;

    /** @var list<array{string, array<int, mixed>, mixed, bool, bool}> key, arguments, value, returned, threw */
    private static array $stack = [];

    /**
     * @var array<string, array{file: string, line: int, parameters: list<string>, docs: Docs, calls: int,
     *     types: array<string, array<string, int>>, contradictions: array<string, array{written: string, mismatch: string, calls: int}>,
     *     deferred: array<string, list<mixed>>}>
     */
    private static array $functions = [];

    private static ?Closure $barrier = null;

    /** @param array<int, mixed> $arguments */
    public static function enter(string $class, string $function, array $arguments): void
    {
        self::$stack[] = [$class === '' ? $function : $class . '::' . $function, $arguments, null, false, false];
    }

    public static function returned(mixed $value): mixed
    {
        $top = array_key_last(self::$stack);
        if ($top !== null) {
            self::$stack[$top][2] = $value;
            self::$stack[$top][3] = true;
        }

        return $value;
    }

    public static function threw(): void
    {
        $top = array_key_last(self::$stack);
        if ($top !== null) {
            self::$stack[$top][4] = true;
        }
    }

    public static function leave(): void
    {
        $frame = array_pop(self::$stack);
        if ($frame === null || $frame[4]) {
            return;
        }
        try {
            self::record(...$frame);
        } catch (Throwable) {
            // Watching must not change what is watched.
        }
    }

    /**
     * Checks the values put off, now that the tests are over and loading a
     * class changes nothing, and writes what was seen to `$path`: each function
     * by its key, with its file relative to `$root`.
     */
    public static function write(string $path, string $root): void
    {
        $root = str_replace('\\', '/', realpath($root) ?: $root);
        $out  = [];
        ksort(self::$functions);
        foreach (self::$functions as $key => &$function) {
            foreach ($function['deferred'] as $slot => $values) {
                $doc = self::doc($function, $slot);
                foreach ($doc === null ? [] : $values as $value) {
                    try {
                        $mismatch = $doc[1]($value, '$');
                    } catch (Throwable) {
                        continue;
                    }
                    if ($mismatch !== null) {
                        self::refused($function, $slot, $doc[0], $mismatch);
                    }
                }
            }
            $named     = str_replace('\\', '/', $function['file']);
            $file      = str_starts_with($named, $root . '/') ? substr($named, strlen($root) + 1) : $named;
            $out[$key] = [
                'file'           => $file,
                'line'           => $function['line'],
                'calls'          => $function['calls'],
                'types'          => $function['types'],
                'contradictions' => $function['contradictions'],
            ];
        }
        unset($function);

        $json = json_encode(['functions' => (object) $out], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE);
        if (file_put_contents($path, $json) === false) {
            throw new RuntimeException("cannot write the observed types to {$path}");
        }
    }

    /** @param array<int, mixed> $arguments */
    private static function record(string $key, array $arguments, mixed $value, bool $returned, bool $threw): void
    {
        self::$functions[$key] ??= self::describe($key);
        $function = &self::$functions[$key];
        $function['calls']++;
        foreach ($function['parameters'] as $index => $name) {
            if (array_key_exists($index, $arguments)) {
                self::slot($function, '$' . $name, $arguments[$index]);
            }
        }
        if ($returned) {
            self::slot($function, 'return', $value);
        }
    }

    /** @return array{file: string, line: int, parameters: list<string>, docs: Docs, calls: int, types: array{}, contradictions: array{}, deferred: array{}} */
    private static function describe(string $key): array
    {
        $reflection = str_contains($key, '::') ? ReflectionMethod::createFromMethodName($key) : new ReflectionFunction($key);
        $names      = [];
        foreach ($reflection->getParameters() as $parameter) {
            if (!$parameter->isVariadic()) {
                $names[] = $parameter->getName();
            }
        }

        return [
            'file'           => realpath((string) $reflection->getFileName()) ?: (string) $reflection->getFileName(),
            'line'           => (int) $reflection->getStartLine(),
            'parameters'     => $names,
            'docs'           => Docs::of($reflection),
            'calls'          => 0,
            'types'          => [],
            'contradictions' => [],
            'deferred'       => [],
        ];
    }

    /**
     * @param array{docs: Docs} $function
     *
     * @return ?array{string, Closure(mixed, string): ?string}
     */
    private static function doc(array $function, string $slot): ?array
    {
        return $slot === 'return' ? $function['docs']->return : ($function['docs']->parameters[substr($slot, 1)] ?? null);
    }

    /** @param array<string, mixed> $function */
    private static function slot(array &$function, string $slot, mixed $value): void
    {
        $type = Values::of($value);
        if (isset($function['types'][$slot][$type]) || count($function['types'][$slot] ?? []) < self::TYPES) {
            $function['types'][$slot][$type] = ($function['types'][$slot][$type] ?? 0) + 1;
        }
        $doc = self::doc($function, $slot);
        // Checking an iterator would use it up, and the caller still needs it.
        if ($doc === null || $value instanceof Traversable || ($function['types'][$slot][$type] ?? 0) > self::CHECKS) {
            return;
        }

        // A check that would load a class is put off: loading one here changes
        // when it loads, and the test may be about to load its file itself.
        self::$barrier ??= static function (string $class): never {
            throw new Deferred($class);
        };
        spl_autoload_register(self::$barrier, true, true);
        try {
            $mismatch = $doc[1]($value, '$');
        } catch (Deferred) {
            if (count($function['deferred'][$slot] ?? []) < self::DEFERRED) {
                $function['deferred'][$slot][] = $value;
            }

            return;
        } finally {
            spl_autoload_unregister(self::$barrier);
        }
        if ($mismatch !== null) {
            self::refused($function, $slot, $doc[0], $mismatch);
        }
    }

    /**
     * The first value refused is the example; the count is every one.
     *
     * @param array<string, mixed> $function
     */
    private static function refused(array &$function, string $slot, string $written, string $mismatch): void
    {
        $function['contradictions'][$slot] ??= ['written' => $written, 'mismatch' => $mismatch, 'calls' => 0];
        $function['contradictions'][$slot]['calls']++;
    }
}
