<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use PhpToken;

/**
 * The class names a piece of PHP may name, read from its tokens: what its
 * `use` imports, every qualified name, and every bare name that starts with a
 * capital, each read against the namespace and the imports where it stands.
 *
 * Over-approximated on purpose: a name that is no class finds no file, and a
 * surplus edge only selects more tests. A trait `use` inside a class is read
 * both as written and against the namespace. Skipped: the names a file
 * declares, members after `->`, `?->` and `::`, and `use function` and
 * `use const`. Not seen: a class named only inside a string.
 */
final class References
{
    private const array SKIP_AFTER = [
        T_OBJECT_OPERATOR, T_NULLSAFE_OBJECT_OPERATOR, T_DOUBLE_COLON, T_FUNCTION, T_CONST,
        T_CLASS, T_INTERFACE, T_TRAIT, T_ENUM, T_NAMESPACE, T_GOTO,
    ];

    private const array NAMES = [T_STRING, T_NAME_QUALIFIED, T_NAME_FULLY_QUALIFIED, T_NAME_RELATIVE];

    /** @return list<string> */
    public static function in(string $code): array
    {
        $tokens = array_values(array_filter(
            PhpToken::tokenize($code),
            static fn (PhpToken $token): bool => !$token->is([T_WHITESPACE, T_COMMENT, T_DOC_COMMENT, T_OPEN_TAG]),
        ));
        $namespace = '';
        $aliases   = [];
        $names     = [];
        $depth     = 0;
        // 1 inside `namespace X { ... }`, where the imports stand one brace in.
        $top = 0;

        for ($at = 0, $count = count($tokens); $at < $count; $at++) {
            $token = $tokens[$at];
            if ($token->is(['{', T_CURLY_OPEN, T_DOLLAR_OPEN_CURLY_BRACES])) {
                $depth++;
                continue;
            }
            if ($token->is('}')) {
                $depth--;
                continue;
            }
            if ($token->is(T_NAMESPACE) && isset($tokens[$at + 1]) && $tokens[$at + 1]->is([T_STRING, T_NAME_QUALIFIED])) {
                $namespace = $tokens[$at + 1]->text;
                $aliases   = [];
                $top       = isset($tokens[$at + 2]) && $tokens[$at + 2]->is('{') ? 1 : 0;
                $at++;
                continue;
            }
            if ($token->is(T_USE)) {
                $next = $tokens[$at + 1] ?? null;
                if ($next === null || $next->is('(') || $next->is([T_FUNCTION, T_CONST])) {
                    continue;
                }
                $end   = self::statementEnd($tokens, $at);
                $trait = $depth !== $top;
                foreach (self::imports(array_slice($tokens, $at + 1, $end - $at - 1)) as $alias => $name) {
                    if ($trait) {
                        $names[] = self::resolve($name, $namespace, $aliases);
                        $names[] = ltrim($name, '\\');
                    } else {
                        $aliases[strtolower($alias)] = $name;
                        $names[]                     = $name;
                    }
                }
                $at = $end;
                continue;
            }
            if (!$token->is(self::NAMES)) {
                continue;
            }
            $before = $tokens[$at - 1] ?? null;
            if ($before !== null && $before->is(self::SKIP_AFTER)) {
                continue;
            }
            if ($token->is(T_STRING) && !ctype_upper($token->text[0])) {
                continue;
            }
            $names[] = self::resolve($token->text, $namespace, $aliases);
        }

        return array_values(array_unique(array_filter($names, static fn (string $name): bool => $name !== '')));
    }

    /**
     * The name as PHP reads it where it stands: absolute as written with a leading `\`, its first
     * part an import when one is named so, else under the namespace.
     *
     * @param array<string, string> $aliases
     */
    private static function resolve(string $name, string $namespace, array $aliases): string
    {
        if (str_starts_with($name, '\\')) {
            return substr($name, 1);
        }
        if (str_starts_with(strtolower($name), 'namespace\\')) {
            return ltrim($namespace . '\\' . substr($name, strlen('namespace\\')), '\\');
        }
        $parts = explode('\\', $name, 2);
        $first = strtolower($parts[0]);
        if (isset($aliases[$first])) {
            return $aliases[$first] . (isset($parts[1]) ? '\\' . $parts[1] : '');
        }

        return ltrim($namespace . '\\' . $name, '\\');
    }

    /**
     * What one `use` statement imports, by the alias it is known by: `A\B`, `A\B as C`, the group
     * form `A\{B, C as D}`, and several at once, `A, B`.
     *
     * @param list<PhpToken> $tokens the statement between `use` and its end
     *
     * @return array<string, string>
     */
    private static function imports(array $tokens): array
    {
        $imports = [];
        $prefix  = '';
        $name    = '';
        $alias   = null;
        $asNext  = false;
        $flush   = static function () use (&$imports, &$prefix, &$name, &$alias): void {
            if ($name !== '') {
                $full                                   = ltrim($prefix . $name, '\\');
                $imports[$alias ?? self::last($full)] = $full;
            }
            $name  = '';
            $alias = null;
        };
        foreach ($tokens as $token) {
            if ($token->is(T_NS_SEPARATOR)) {
                $name .= '\\';
            } elseif ($token->is('{')) {
                $prefix = rtrim($name, '\\') . '\\';
                $name   = '';
            } elseif ($token->is([',', '}'])) {
                $flush();
            } elseif ($token->is(T_AS)) {
                $asNext = true;
            } elseif ($token->is(self::NAMES)) {
                if ($asNext) {
                    $alias  = $token->text;
                    $asNext = false;
                } else {
                    $name .= $token->text;
                }
            } elseif ($token->is([T_FUNCTION, T_CONST])) {
                // `use A\{function f}`: a function, which no file answers.
                $name = '';
            }
        }
        $flush();

        return $imports;
    }

    private static function last(string $name): string
    {
        $at = strrpos($name, '\\');

        return $at === false ? $name : substr($name, $at + 1);
    }

    /**
     * Where a `use` statement ends: its `;`, or the `}` of a trait's adaptation block, which no
     * `;` follows, where a group import's `}` is followed by one.
     *
     * @param list<PhpToken> $tokens
     */
    private static function statementEnd(array $tokens, int $at): int
    {
        $depth = 0;
        $count = count($tokens);
        for ($i = $at + 1; $i < $count; $i++) {
            $token = $tokens[$i];
            if ($token->is(';') && $depth === 0) {
                return $i;
            }
            if ($token->is('{')) {
                $depth++;
            } elseif ($token->is('}')) {
                $depth--;
                if ($depth === 0 && !($tokens[$i + 1] ?? null)?->is(';')) {
                    return $i;
                }
            }
        }

        return $count - 1;
    }
}
