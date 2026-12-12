<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Closure;
use Error;

/**
 * A PHPStan type string read as a check of a value: toMatchShape()'s grammar,
 * and the phpdoc types an observed run holds to what the tests pass (Observe).
 *
 * The reading is PHPStan's: `array{...}` allows keys it does not name, a key
 * written `name?:` may be missing, a shape without keys is read by position,
 * and a class name is fully qualified. A misfit names the first place the
 * value stops fitting, `$.tags[1]: expected string, got 2`. A type the grammar
 * does not know is refused when the string is read, never passed.
 *
 * What it reads: the scalar types and their refinements (`non-empty-string`,
 * `positive-int`, `int<1, max>`, `lowercase-string`), `mixed`, `null`, `void`,
 * `never`, `true`, `false`, string, int and float literals, `?T`, `A|B`, `A&B`,
 * `(T)`, `T[]`, `list<T>`, `non-empty-list<T>`, `array<V>`, `array<K, V>`,
 * `non-empty-array<...>`, `iterable<...>`, `array{...}`, `list{...}`,
 * `class-string` and `class-string<T>`, and a class, interface or enum by name.
 *
 * toMatchShape refuses a class it cannot load. Read `loose`, as a phpdoc is,
 * a name is checked by `instanceof` alone, which loads nothing: an object of a
 * class not loaded is not there to check.
 */
final class Shape
{
    /** The words a type is spelled with that name no class: never resolved against a namespace. */
    public const array KEYWORDS = [
        'mixed', 'null', 'void', 'never', 'true', 'false', 'bool', 'boolean', 'int', 'integer', 'float', 'double',
        'numeric', 'string', 'scalar', 'array', 'list', 'iterable', 'object', 'callable', 'resource', 'empty',
        'array-key', 'class-string', 'min', 'max',
    ];

    private const string TOKEN ='/\G\s*(\'(?:[^\'\\\\]|\\\\.)*\'|"(?:[^"\\\\]|\\\\.)*"|-?\d+(?:\.\d+)?|\.\.\.|\[\]|[\\\\A-Za-z_][\\\\A-Za-z0-9_-]*|[<>{}(),:?|&])/';

    /** @var array<string, Closure(mixed, string): ?string> each type string read once per run, by reading */
    private static array $read = [];

    /** @var list<string> */
    private array $tokens = [];

    private int $at = 0;

    private function __construct(private readonly string $source, private readonly bool $loose)
    {
        $offset = 0;
        while (preg_match(self::TOKEN, $source, $match, 0, $offset) === 1) {
            $this->tokens[] = $match[1];
            $offset += strlen($match[0]);
        }
        if (trim(substr($source, $offset)) !== '') {
            $this->refuse('nothing it reads from `' . substr($source, $offset) . '`');
        }
    }

    /** Null when `$value` fits `$type`, else where and how it stops fitting. */
    public static function misfit(string $type, mixed $value): ?string
    {
        $check = self::$read['strict ' . $type] ??= (new self($type, false))->whole();

        return $check($value, '$');
    }

    /**
     * The check a phpdoc type makes, its names already fully qualified; an Error
     * when the grammar does not read it.
     *
     * @return Closure(mixed, string): ?string
     */
    public static function loose(string $type): Closure
    {
        return self::$read['loose ' . $type] ??= (new self($type, true))->whole();
    }

    /** @return Closure(mixed, string): ?string */
    private function whole(): Closure
    {
        [$check] = $this->union();
        if ($this->at < count($this->tokens)) {
            $this->refuse('nothing after the type');
        }

        return $check;
    }

    /** @return array{Closure(mixed, string): ?string, string} the check and the type as written */
    private function union(): array
    {
        $parts = [$this->intersection()];
        while ($this->peek() === '|') {
            $this->at++;
            $parts[] = $this->intersection();
        }
        if (count($parts) === 1) {
            return $parts[0];
        }
        $checks = array_column($parts, 0);
        $text   = implode('|', array_column($parts, 1));

        return [static function (mixed $value, string $path) use ($checks, $text): ?string {
            foreach ($checks as $check) {
                if ($check($value, $path) === null) {
                    return null;
                }
            }

            return self::expected($path, $text, $value);
        }, $text];
    }

    /** @return array{Closure(mixed, string): ?string, string} every part fits, the first misfit named */
    private function intersection(): array
    {
        $parts = [$this->postfix()];
        while ($this->peek() === '&') {
            $this->at++;
            $parts[] = $this->postfix();
        }
        if (count($parts) === 1) {
            return $parts[0];
        }
        $checks = array_column($parts, 0);

        return [static function (mixed $value, string $path) use ($checks): ?string {
            foreach ($checks as $check) {
                if (($misfit = $check($value, $path)) !== null) {
                    return $misfit;
                }
            }

            return null;
        }, implode('&', array_column($parts, 1))];
    }

    /** @return array{Closure(mixed, string): ?string, string} `T[]` is `array<T>` */
    private function postfix(): array
    {
        $type = $this->atom();
        while ($this->peek() === '[]') {
            $this->at++;
            $type = $this->map('array', false, null, $type, $type[1] . '[]');
        }

        return $type;
    }

    /** @return array{Closure(mixed, string): ?string, string} */
    private function atom(): array
    {
        $token = $this->next();
        if ($token === '?') {
            [$inner, $text] = $this->atom();

            return [static fn (mixed $value, string $path): ?string => $value === null ? null : $inner($value, $path), '?' . $text];
        }
        if ($token === '(') {
            $type = $this->union();
            $this->expect(')');

            return $type;
        }
        if ($token[0] === "'" || $token[0] === '"') {
            return self::exact(stripcslashes(substr($token, 1, -1)), $token);
        }
        if (preg_match('/^-?\d+$/', $token) === 1) {
            return self::exact((int) $token, $token);
        }
        if (preg_match('/^-?\d+\.\d+$/', $token) === 1) {
            return self::exact((float) $token, $token);
        }
        if (preg_match('/^[\\\\A-Za-z_]/', $token) !== 1) {
            $this->at--;
            $this->refuse("a type, not `{$token}`");
        }

        return match ($this->peek()) {
            '<'     => $this->generic($token),
            '{'     => $this->shape($token),
            default => $this->named($token),
        };
    }

    /** @return array{Closure(mixed, string): ?string, string} */
    private static function exact(string|int|float $literal, string $text): array
    {
        return [static fn (mixed $value, string $path): ?string => $value === $literal ? null : self::expected($path, $text, $value), $text];
    }

    /** @return array{Closure(mixed, string): ?string, string} */
    private function named(string $name): array
    {
        $test = match (strtolower($name)) {
            'mixed'                             => static fn (mixed $v): bool => true,
            'null', 'void'                      => static fn (mixed $v): bool => $v === null,
            'never'                             => static fn (mixed $v): bool => false,
            'true'                              => static fn (mixed $v): bool => $v === true,
            'false'                             => static fn (mixed $v): bool => $v === false,
            'bool', 'boolean'                   => is_bool(...),
            'int', 'integer'                    => is_int(...),
            'positive-int'                      => static fn (mixed $v): bool => is_int($v) && $v > 0,
            'negative-int'                      => static fn (mixed $v): bool => is_int($v) && $v < 0,
            'non-negative-int'                  => static fn (mixed $v): bool => is_int($v) && $v >= 0,
            'non-positive-int'                  => static fn (mixed $v): bool => is_int($v) && $v <= 0,
            'non-zero-int'                      => static fn (mixed $v): bool => is_int($v) && $v !== 0,
            'float', 'double'                   => is_float(...),
            'numeric'                           => is_numeric(...),
            'string'                            => is_string(...),
            'non-empty-string'                  => static fn (mixed $v): bool => is_string($v) && $v !== '',
            'non-falsy-string', 'truthy-string' => static fn (mixed $v): bool => is_string($v) && $v !== '' && $v !== '0',
            'numeric-string'                    => static fn (mixed $v): bool => is_string($v) && is_numeric($v),
            'lowercase-string'                  => static fn (mixed $v): bool => is_string($v) && strtolower($v) === $v,
            'class-string'                      => static fn (mixed $v): bool => is_string($v) && (class_exists($v) || interface_exists($v) || enum_exists($v) || trait_exists($v)),
            'array-key'                         => static fn (mixed $v): bool => is_int($v) || is_string($v),
            'scalar'                            => is_scalar(...),
            'array'                             => is_array(...),
            'non-empty-array'                   => static fn (mixed $v): bool => is_array($v) && $v !== [],
            'list'                              => static fn (mixed $v): bool => is_array($v) && array_is_list($v),
            'non-empty-list'                    => static fn (mixed $v): bool => is_array($v) && $v !== [] && array_is_list($v),
            'iterable'                          => is_iterable(...),
            'object'                            => is_object(...),
            'callable'                          => is_callable(...),
            'resource'                          => is_resource(...),
            'empty'                             => static fn (mixed $v): bool => empty($v),
            default                             => $this->classOf($name),
        };

        return [static fn (mixed $value, string $path): ?string => $test($value) ? null : self::expected($path, $name, $value), $name];
    }

    /** @return Closure(mixed): bool */
    private function classOf(string $name): Closure
    {
        $class = ltrim($name, '\\');
        if ($this->loose) {
            // A word of PHPStan's this grammar does not know, never a class name.
            if (str_contains($class, '-')) {
                $this->refuse("no type {$name} it reads");
            }
        } elseif (!class_exists($class) && !interface_exists($class) && !enum_exists($class)) {
            $this->refuse("no type, class, interface or enum named {$name}");
        }

        return static fn (mixed $v): bool => $v instanceof $class;
    }

    /** @return array{Closure(mixed, string): ?string, string} */
    private function generic(string $name): array
    {
        $kind = strtolower($name);
        $this->expect('<');
        if ($kind === 'int') {
            $low = $this->bound();
            $this->expect(',');
            $high = $this->bound();
            $this->expect('>');
            $text = "int<{$low}, {$high}>";

            return [static fn (mixed $value, string $path): ?string => is_int($value)
                && ($low === 'min' || $value >= (int) $low)
                && ($high === 'max' || $value <= (int) $high) ? null : self::expected($path, $text, $value), $text];
        }

        $args = [$this->union()];
        while ($this->peek() === ',') {
            $this->at++;
            $args[] = $this->union();
        }
        $this->expect('>');
        $text = $name . '<' . implode(', ', array_column($args, 1)) . '>';

        if ($kind === 'class-string' && count($args) === 1) {
            return $this->classString($args[0], $text);
        }
        if (in_array($kind, ['list', 'non-empty-list'], true) && count($args) === 1) {
            [$item] = $args[0];
            $filled = $kind === 'non-empty-list';

            return [static function (mixed $value, string $path) use ($filled, $item, $text): ?string {
                if (!is_array($value) || !array_is_list($value) || ($filled && $value === [])) {
                    return self::expected($path, $text, $value);
                }
                foreach ($value as $at => $one) {
                    if (($misfit = $item($one, self::child($path, $at))) !== null) {
                        return $misfit;
                    }
                }

                return null;
            }, $text];
        }
        if (in_array($kind, ['array', 'non-empty-array', 'iterable'], true) && count($args) <= 2) {
            return $this->map($kind, $kind === 'non-empty-array', count($args) === 2 ? $args[0] : null, $args[count($args) - 1], $text);
        }

        $this->refuse("no type {$name} takes " . count($args) . ' type arguments');
    }

    /**
     * `array<K, V>` or `iterable<K, V>`: every key and value fits. An iterable
     * that is no array is left unwalked, since walking it would use it up.
     *
     * @param ?array{Closure(mixed, string): ?string, string} $key
     * @param array{Closure(mixed, string): ?string, string}  $item
     *
     * @return array{Closure(mixed, string): ?string, string}
     */
    private function map(string $kind, bool $filled, ?array $key, array $item, string $text): array
    {
        $keyCheck  = $key[0] ?? null;
        $itemCheck = $item[0];
        $iterable  = $kind === 'iterable';

        return [static function (mixed $value, string $path) use ($filled, $keyCheck, $itemCheck, $iterable, $text): ?string {
            if ($iterable ? !is_iterable($value) : !is_array($value)) {
                return self::expected($path, $text, $value);
            }
            if (!is_array($value)) {
                return null;
            }
            if ($filled && $value === []) {
                return self::expected($path, $text, $value);
            }
            foreach ($value as $at => $one) {
                if ($keyCheck !== null ? $keyCheck($at, $path) !== null : !is_int($at) && !is_string($at)) {
                    return "{$path}: the key " . Export::value($at) . " does not fit {$text}";
                }
                if (($misfit = $itemCheck($one, self::child($path, $at))) !== null) {
                    return $misfit;
                }
            }

            return null;
        }, $text];
    }

    /**
     * `class-string<T>`: a string naming a class that is T, or an interface, enum
     * or class under T's union or intersection.
     *
     * @param array{Closure(mixed, string): ?string, string} $of
     *
     * @return array{Closure(mixed, string): ?string, string}
     */
    private function classString(array $of, string $text): array
    {
        $names = preg_split('/\s*[|&]\s*/', trim($of[1], '()')) ?: [];
        $all   = str_contains($of[1], '&');

        return [static function (mixed $value, string $path) use ($names, $all, $text): ?string {
            if (!is_string($value) || !(class_exists($value) || interface_exists($value) || enum_exists($value))) {
                return self::expected($path, $text, $value);
            }
            $fits = array_map(
                static fn (string $name): bool => in_array(strtolower($name), ['object', 'mixed'], true) || is_a($value, ltrim($name, '\\'), true),
                $names,
            );

            return ($all ? !in_array(false, $fits, true) : in_array(true, $fits, true)) ? null : self::expected($path, $text, $value);
        }, $text];
    }

    /**
     * `array{...}` or `list{...}`: each key it names, by name or by position, is
     * there and fits, unless it is written `name?:`; keys it does not name are
     * the value's own, and `...<K, V>` names nothing more.
     *
     * @return array{Closure(mixed, string): ?string, string}
     */
    private function shape(string $name): array
    {
        $kind = strtolower($name);
        if (!in_array($kind, ['array', 'list', 'non-empty-array', 'non-empty-list'], true)) {
            $this->refuse("{$name}{...} is no shape: a shape is array{...} or list{...}");
        }
        $this->expect('{');
        $entries  = [];
        $position = 0;
        while ($this->peek() !== '}') {
            if ($this->peek() === '...') {
                $this->at++;
                if ($this->peek() === '<') {
                    $this->generic('array');
                }
            } elseif ($this->peek(1) === ':' || ($this->peek(1) === '?' && $this->peek(2) === ':')) {
                $key      = $this->key();
                $optional = $this->peek() === '?';
                $this->at += $optional ? 2 : 1;
                $entries[] = [$key, $optional, ...$this->union()];
            } else {
                $entries[] = [$position++, false, ...$this->union()];
            }
            if ($this->peek() !== ',') {
                break;
            }
            $this->at++;
        }
        $this->expect('}');

        $list = str_contains($kind, 'list');
        $text = $name . '{' . implode(', ', array_map(
            static fn (array $entry): string => (is_int($entry[0]) && !$entry[1] ? '' : $entry[0] . ($entry[1] ? '?' : '') . ': ') . $entry[3],
            $entries,
        )) . '}';

        return [static function (mixed $value, string $path) use ($entries, $list, $text): ?string {
            if (!is_array($value) || ($list && !array_is_list($value))) {
                return self::expected($path, $text, $value);
            }
            foreach ($entries as [$key, $optional, $check, $type]) {
                if (!array_key_exists($key, $value)) {
                    if ($optional) {
                        continue;
                    }

                    return self::child($path, $key) . ": missing, expected {$type}";
                }
                if (($misfit = $check($value[$key], self::child($path, $key))) !== null) {
                    return $misfit;
                }
            }

            return null;
        }, $text];
    }

    /** A shape's key as written: a name, a number, or a quoted string. */
    private function key(): string|int
    {
        $token = $this->next();
        if ($token[0] === "'" || $token[0] === '"') {
            return stripcslashes(substr($token, 1, -1));
        }

        return preg_match('/^-?\d+$/', $token) === 1 ? (int) $token : $token;
    }

    /** An `int<...>` bound: a number, `min` or `max`. */
    private function bound(): string
    {
        $token = $this->next();
        if ($token !== 'min' && $token !== 'max' && preg_match('/^-?\d+$/', $token) !== 1) {
            $this->refuse("an int<...> bound is a number, min or max, not {$token}");
        }

        return $token;
    }

    private static function child(string $path, string|int $key): string
    {
        return is_int($key) ? "{$path}[{$key}]" : "{$path}.{$key}";
    }

    private static function expected(string $path, string $type, mixed $value): string
    {
        return "{$path}: expected {$type}, got " . Export::value($value);
    }

    private function peek(int $ahead = 0): ?string
    {
        return $this->tokens[$this->at + $ahead] ?? null;
    }

    private function next(): string
    {
        return $this->tokens[$this->at++] ?? $this->refuse('the type ends too soon');
    }

    private function expect(string $token): void
    {
        if ($this->next() !== $token) {
            $this->at--;
            $this->refuse("expected `{$token}`");
        }
    }

    private function refuse(string $why): never
    {
        throw new Error(($this->loose ? 'cannot read the type' : 'toMatchShape cannot read') . " `{$this->source}`: {$why}");
    }
}
