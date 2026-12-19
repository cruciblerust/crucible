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
use PHPStan\Analyser\Scope;
use PHPStan\Node\InClassMethodNode;
use PHPStan\Rules\IdentifierRuleError;
use PHPStan\Rules\Rule;
use PHPStan\Rules\RuleErrorBuilder;
use PHPStan\Type\MixedType;
use PHPStan\Type\Type;
use Crucible2\Runner\PHPStan\Coverage\ObservedTypes;

use function sprintf;

/**
 * An array or iterable whose docblock names no value type, with the
 * type the tests were seen passing or returning (phpstan/phpstan#2918):
 * what static analysis cannot know about data from json_decode(), a
 * database or a framework, a test run has watched.
 *
 * @implements Rule<InClassMethodNode>
 */
final readonly class ObservedIterableTypeRule implements Rule
{
    public function __construct(private ObservedTypes $observed) {}

    public function getNodeType(): string
    {
        return InClassMethodNode::class;
    }

    /**
     * @return list<IdentifierRuleError>
     */
    public function processNode(Node $node, Scope $scope): array
    {
        if ($this->observed->file === null) {
            return [];
        }

        $scope->trackFileDependency($this->observed->file);

        $reflection = $node->getMethodReflection();
        $function   = $node->getClassReflection()->getName() . '::' . $reflection->getName();
        $variant    = $reflection->getOnlyVariant();
        $errors     = [];

        foreach ($variant->getParameters() as $parameter) {
            $seen = $this->untyped($parameter->getType()) ? $this->observed->of($function, '$' . $parameter->getName()) : null;

            if ($seen !== null) {
                $errors[] = RuleErrorBuilder::message(sprintf('Parameter $%s of %s() names no value type; the tests passed %s.', $parameter->getName(), $function, $seen))
                    ->identifier('observedType.iterableValue')
                    ->tip(sprintf('@param %s $%s', $seen, $parameter->getName()))
                    ->build();
            }
        }

        $seen = $this->untyped($variant->getReturnType()) ? $this->observed->of($function, 'return') : null;

        if ($seen !== null) {
            $errors[] = RuleErrorBuilder::message(sprintf('%s() names no value type for what it returns; the tests saw %s.', $function, $seen))
                ->identifier('observedType.iterableValue')
                ->tip(sprintf('@return %s', $seen))
                ->build();
        }

        return $errors;
    }

    /**
     * The case PHPStan's missingType.iterableValue reports: an iterable
     * whose value type nothing states, its own docblock or an inherited one.
     */
    private function untyped(Type $type): bool
    {
        $value = $type->getIterableValueType();

        return $type->isIterable()->yes() && $value instanceof MixedType && !$value->isExplicitMixed();
    }
}
