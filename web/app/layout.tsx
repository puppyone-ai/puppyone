import { DeploymentProvider } from '@/contexts/Deployment';
import './globals.css';
import { getServerDeployment } from '@/lib/server-deployment';
import '@xyflow/react/dist/style.css';
import type { Viewport } from 'next';
import type { ReactNode } from 'react';
import { GeistSans } from 'geist/font/sans';
import { GeistMono } from 'geist/font/mono';
import { NextIntlClientProvider } from 'next-intl';
import { getLocale, getMessages } from 'next-intl/server';
import { AccountProvider } from '@/contexts/AccountProvider';
import { AccountQueries } from '@/contexts/AccountQueries';
import { TaskProvider } from '@/contexts/TaskProvider';
import { BackgroundTaskNotifier } from '../components/BackgroundTaskNotifier';
import { SWRGlobalProvider } from './SWRProvider';
import { ThemeProvider } from '../components/theme/ThemeProvider';
import { ScrollbarActivity } from '../components/ScrollbarActivity';

export const viewport: Viewport = {
  width: 'device-width',
  initialScale: 1,
  viewportFit: 'cover',
  interactiveWidget: 'resizes-content',
};

export const metadata = {
  title: 'puppyone | Context base for AI agents',
  description: 'Context base for AI agents',
};

export default async function RootLayout({ children }: Readonly<{ children: ReactNode }>) {
  const [locale, messages, deployment] = await Promise.all([getLocale(), getMessages(), getServerDeployment()]);

  return (
    <html
      lang={locale}
      suppressHydrationWarning
      className={`${GeistSans.variable} ${GeistMono.variable}`}
    >
      <head />
      <body>
        <NextIntlClientProvider locale={locale} messages={messages}>
          <ThemeProvider>
            <SWRGlobalProvider>
              <DeploymentProvider initial={deployment}>
                <AccountProvider>
                  <AccountQueries>
                    <TaskProvider>
                      <ScrollbarActivity />
                      {children}
                      <BackgroundTaskNotifier />
                    </TaskProvider>
                  </AccountQueries>
                </AccountProvider>
              </DeploymentProvider>
            </SWRGlobalProvider>
          </ThemeProvider>
        </NextIntlClientProvider>
      </body>
    </html>
  );
}
