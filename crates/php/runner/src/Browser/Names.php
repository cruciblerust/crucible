<?php

declare(strict_types=1);

namespace Crucible2\Runner\Browser;

use LogicException;

/**
 * The names Crucible's browser tier gives a test, answered by crucible's own classes once
 * the run declares a browser (`[php.browser]` in the root crucible.toml). Aliased before the
 * bootstrap, as the phpunit names are: a project that installs Crucible too still reaches
 * crucible's here, and a name already declared refuses the run.
 */
final class Names
{
    /** @var array<string, class-string> Crucible's name => crucible's class */
    public const array NAMES = [
        'LucianoPereira\Crucible\Browser\Browsing'                  => Browsing::class,
        'LucianoPereira\Crucible\Browser\Playwright\Page'           => Page::class,
        'LucianoPereira\Crucible\Browser\BrowserProtocolException'  => ProtocolError::class,
        'LucianoPereira\Crucible\Browser\Server\RequestHandler'     => RequestHandler::class,
        'LucianoPereira\Crucible\Browser\Server\HttpRequest'        => HttpRequest::class,
        'LucianoPereira\Crucible\Browser\Server\HttpResponse'       => HttpResponse::class,
        'LucianoPereira\Crucible\Bridge\Laravel\BrowserKernelHandler' => KernelHandler::class,
    ];

    /** @param string $handler the declared request handler's class */
    public static function install(string $handler): void
    {
        $taken = array_filter(array_keys(self::NAMES), static fn (string $name): bool => class_exists($name, false) || interface_exists($name, false));
        if ($taken !== []) {
            throw new LogicException(implode(', ', $taken) . ' already declared before the bootstrap; crucible answers none of the browser names');
        }
        foreach (self::NAMES as $name => $class) {
            class_alias($class, $name);
        }
        Browsing::$handler = $handler;
    }
}
