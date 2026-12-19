<?php

declare(strict_types=1);
/*
 * This file is part of Crucible.
 *
 * Copyright (c) 2026 Luciano Federico Pereira
 * Licensed under the MIT License.
 */

namespace Crucible2\Runner\PHPStan\Rules;

use PhpParser\Node;
use PhpParser\Node\Arg;
use PhpParser\Node\Expr;
use PhpParser\Node\Expr\Array_;
use PhpParser\Node\Expr\ArrayDimFetch;
use PhpParser\Node\Expr\Assign;
use PhpParser\Node\Expr\AssignOp;
use PhpParser\Node\Expr\BinaryOp;
use PhpParser\Node\Expr\Cast;
use PhpParser\Node\Expr\FuncCall;
use PhpParser\Node\Expr\Match_;
use PhpParser\Node\Expr\NullsafePropertyFetch;
use PhpParser\Node\Expr\PropertyFetch;
use PhpParser\Node\Expr\Ternary;
use PhpParser\Node\Expr\Variable;
use PhpParser\Node\Name;
use PhpParser\Node\Scalar\InterpolatedString;

use function array_map;
use function in_array;
use function is_string;
use function strtolower;

/**
 * Which sensitive parameters an expression carries as they are. Only the
 * expressions that hand a value on count: a variable holding it, a string
 * built from it, a branch of `??`, `?:` or `match` that may be it, a cast
 * to something other than bool, an element or property of it, an array
 * value, and the formatting functions. Anything that only looks at the
 * value, a comparison, `isset()`, `empty()`, `count()`, `!`, or any other
 * call, yields something else.
 */
final class SensitiveValue
{
    /** Calls a value passes through unchanged into a string. */
    private const array PASS_THROUGH = [
        'sprintf', 'vsprintf', 'implode', 'join', 'json_encode', 'var_export', 'print_r', 'serialize', 'strval', 'trim',
    ];

    /**
     * @param array<string, array<string, true>> $variables each variable => the sensitive parameters it holds
     *
     * @return array<string, true> the parameters the expression carries
     */
    public static function carried(Node $node, array $variables): array
    {
        if ($variables === []) {
            return [];
        }

        return match (true) {
            $node instanceof Variable => is_string($node->name) ? $variables[$node->name] ?? [] : [],
            $node instanceof Arg      => self::carried($node->value, $variables),
            $node instanceof BinaryOp\Concat,
            $node instanceof BinaryOp\Coalesce  => self::carried($node->left, $variables) + self::carried($node->right, $variables),
            $node instanceof InterpolatedString => self::all($node->parts, $variables),
            $node instanceof Ternary            => self::carried($node->if ?? $node->cond, $variables) + self::carried($node->else, $variables),
            $node instanceof Match_             => self::all(array_map(static fn(Node\MatchArm $arm): Expr => $arm->body, $node->arms), $variables),
            $node instanceof Cast\Bool_         => [],
            $node instanceof Cast               => self::carried($node->expr, $variables),
            $node instanceof ArrayDimFetch,
            $node instanceof PropertyFetch,
            $node instanceof NullsafePropertyFetch => self::carried($node->var, $variables),
            // An array's keys are names, not values.
            $node instanceof Array_ => self::all(array_map(static fn(Node\ArrayItem $item): Expr => $item->value, $node->items), $variables),
            $node instanceof Assign => self::carried($node->expr, $variables),
            $node instanceof AssignOp\Concat,
            $node instanceof AssignOp\Coalesce => self::carried($node->var, $variables) + self::carried($node->expr, $variables),
            $node instanceof FuncCall          => self::passedThrough($node, $variables),
            default                            => [],
        };
    }

    /**
     * @param array<Node>                        $nodes
     * @param array<string, array<string, true>> $variables
     *
     * @return array<string, true>
     */
    private static function all(array $nodes, array $variables): array
    {
        $carried = [];

        foreach ($nodes as $node) {
            $carried += self::carried($node, $variables);
        }

        return $carried;
    }

    /**
     * @param array<string, array<string, true>> $variables
     *
     * @return array<string, true>
     */
    private static function passedThrough(FuncCall $call, array $variables): array
    {
        if (!$call->name instanceof Name || !in_array(strtolower($call->name->toString()), self::PASS_THROUGH, true)) {
            return [];
        }

        return self::all($call->getArgs(), $variables);
    }
}
