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
use PHPStan\Node\CollectedDataNode;
use PHPStan\Rules\IdentifierRuleError;
use PHPStan\Rules\Rule;
use PHPStan\Rules\RuleErrorBuilder;
use Crucible2\Runner\PHPStan\Collectors\MethodNotCoveredCollector;

use function sprintf;

/**
 * A method with executable lines that no test covers, reported once
 * from what MethodNotCoveredCollector found in every file.
 *
 * @implements Rule<CollectedDataNode>
 */
final class MethodNotCoveredRule implements Rule
{
    public function getNodeType(): string
    {
        return CollectedDataNode::class;
    }

    /**
     * @return list<IdentifierRuleError>
     */
    public function processNode(Node $node, Scope $scope): array
    {
        $reported = [];
        $errors   = [];

        foreach ($node->get(MethodNotCoveredCollector::class) as $methods) {
            // The file the method is declared in: a trait's own, not the
            // file of each class that uses it.
            foreach ($methods as [$method, $line, $file]) {
                if (isset($reported[$file . "\0" . $method])) {
                    continue;
                }

                $reported[$file . "\0" . $method] = true;
                $errors[]                         = RuleErrorBuilder::message(sprintf('Method %s() is not covered by any test.', $method))
                    ->identifier('coverage.untestedMethod')
                    ->file($file)
                    ->line($line)
                    ->build();
            }
        }

        return $errors;
    }
}
