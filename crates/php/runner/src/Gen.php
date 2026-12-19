<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Closure;
use Error;

/** A generator for property() tests: draws values of a simple type or a PHPStan shape. */
final class Gen
{
    private function __construct(private readonly Closure $draw) {}

    public static function int(int $min = 0, int $max = 100): self
    {
        return new self(static fn (): int => random_int($min, max($min, $max)));
    }

    public static function string(int $min = 0, int $max = 12): self
    {
        return new self(static function () use ($min, $max): string {
            $length = random_int($min, max($min, $max));
            $alphabet = 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789';
            $text = '';
            for ($i = 0; $i < $length; $i++) {
                $text .= $alphabet[random_int(0, strlen($alphabet) - 1)];
            }
            return $text;
        });
    }

    public static function bool(): self
    {
        return new self(static fn (): bool => (bool) random_int(0, 1));
    }

    public static function float(): self
    {
        return new self(static fn (): float => random_int(-1000, 1000) / 10);
    }

    /** @param Gen|Closure $item */
    public static function array(self $item, int $min = 0, int $max = 5): self
    {
        return new self(static function () use ($item, $min, $max): array {
            $count = random_int($min, max($min, $max));
            $out = [];
            for ($i = 0; $i < $count; $i++) {
                $out[] = $item->draw();
            }
            return $out;
        });
    }

    public static function oneOf(self ...$gens): self
    {
        return new self(static function () use ($gens): mixed {
            if ($gens === []) {
                throw new Error('Gen::oneOf needs at least one generator');
            }
            return $gens[random_int(0, count($gens) - 1)]->draw();
        });
    }

    /** Draw from a PHPStan-shaped type string: int, positive-int, non-empty-string, bool, float, list<T>, array{k: T}. */
    public static function of(string $type): self
    {
        $type = trim($type);
        if ($type === 'int' || $type === 'integer') {
            return self::int(-100, 100);
        }
        if ($type === 'positive-int') {
            return self::int(1, 100);
        }
        if ($type === 'negative-int') {
            return self::int(-100, -1);
        }
        if ($type === 'non-empty-string') {
            return self::string(1, 12);
        }
        if ($type === 'string' || $type === 'class-string') {
            return self::string(0, 12);
        }
        if ($type === 'bool' || $type === 'boolean') {
            return self::bool();
        }
        if ($type === 'float' || $type === 'numeric') {
            return self::float();
        }
        if (preg_match('/^list<(.+)>$/', $type, $m) === 1 || preg_match('/^array<(.+)>$/', $type, $m) === 1) {
            return self::array(self::of($m[1]));
        }
        if (preg_match('/^array\{(.*)\}$/s', $type, $m) === 1) {
            $fields = self::splitFields($m[1]);
            return new self(static function () use ($fields): array {
                $out = [];
                foreach ($fields as $key => $fieldType) {
                    $out[$key] = self::of(trim($fieldType))->draw();
                }
                return $out;
            });
        }
        throw new Error("Gen::of cannot draw the type `{$type}`");
    }

    /** @return array<string, string> */
    private static function splitFields(string $body): array
    {
        $fields = [];
        $depth = 0;
        $part = '';
        $parts = [];
        foreach (str_split($body . ',') as $ch) {
            if ($ch === '<' || $ch === '{' || $ch === '(') {
                $depth++;
            } elseif ($ch === '>' || $ch === '}' || $ch === ')') {
                $depth--;
            }
            if ($ch === ',' && $depth === 0) {
                $parts[] = $part;
                $part = '';
            } else {
                $part .= $ch;
            }
        }
        foreach ($parts as $entry) {
            if (trim($entry) === '') {
                continue;
            }
            $pair = explode(':', $entry, 2);
            if (count($pair) === 2) {
                $fields[trim($pair[0])] = $pair[1];
            } else {
                $fields[] = $pair[0];
            }
        }
        return $fields;
    }

    public function draw(): mixed
    {
        return ($this->draw)();
    }
}
